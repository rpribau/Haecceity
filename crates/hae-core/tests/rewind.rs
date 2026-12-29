//! RW2 (docs/design/REWIND.md §4 to §6): going back in a chat and bringing the turns back, through
//! the engine; what each store holds after it; and a crash between the steps, whose state is made
//! from the files of the runs around it. Every folder is temporary; no model is contacted.
#![cfg(unix)]

mod common;

use std::collections::BTreeMap;
use std::fs::Permissions;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use common::*;
use hae_core::checkpoints::{Checkpoints, Line, MAX_REDO, Redo, RedoState};
use hae_core::knowledge::read_trace;
use hae_core::{EngineDeps, EngineHandle, Session, SessionStore, TraceRecord, standing};
use hae_knowledge::journal;
use hae_protocol::{
    AgentEvent, Message, Op, PermissionMode, PermissionReply, RewindWhat, TurnEnd, Usage, WentBack,
};
use hae_tools::{Tool, ToolRegistry};
use serde_json::{Value, json};

const TURN_RUNS: &str = "A turn is running. Stop it first (Esc), then go back.";
const WAITS: &str = "A message is waiting to start. Let it run or stop it, then go back.";
const ELSEWHERE: &str = "This chat was taken back in another window. Open it again there \
     (/resume): what this window did since is not saved.";
const OLD_LIST: &str = "The chat changed since this list was made. Look again.";
const REDO_OVER: &str = "Nothing to bring back: you sent a message after going back.";
const HELD_2: &str = "Going back stopped half-way last time. Choose /redo or /rewind 2 before you \
     send a message.";

/// An engine on a folder the test holds, so that two can run on it, or one after the other.
struct Window {
    handle: EngineHandle,
    provider: Arc<ScriptedProvider>,
    dir: PathBuf,
    id: String,
    /// What it said before it took an op.
    opened: Vec<AgentEvent>,
}

/// The reply to a command, and the events before it.
#[derive(Debug)]
struct Answer {
    text: String,
    error: bool,
    data: Value,
    before: Vec<AgentEvent>,
}

impl Answer {
    fn done(self) -> Self {
        assert!(!self.error, "{self:?}");
        self
    }

    fn refused(self, why: &str) {
        assert!(self.error, "{self:?}");
        assert_eq!(self.text, why);
        assert_eq!(self.data["refused"], why);
        assert!(loaded(&self.before).is_none());
    }

    fn went(&self) -> WentBack {
        serde_json::from_value(self.data["went_back"].clone()).unwrap()
    }
}

/// The session a `SessionLoaded` of `events` shows, and its `went_back`.
fn loaded(events: &[AgentEvent]) -> Option<(&str, &[Message], Option<&WentBack>)> {
    events.iter().find_map(|e| match e {
        AgentEvent::SessionLoaded {
            session_id,
            messages,
            went_back,
            ..
        } => Some((session_id.as_str(), &messages[..], went_back.as_ref())),
        _ => None,
    })
}

fn errors(events: &[AgentEvent]) -> Vec<&str> {
    (events.iter())
        .filter_map(|e| match e {
            AgentEvent::Error { message } => Some(message.as_str()),
            _ => None,
        })
        .collect()
}

fn sessions(dir: &Path) -> SessionStore {
    SessionStore {
        dir: dir.join("sessions"),
    }
}

fn setup(dir: &Path, script: Vec<Reply>, config: Value) -> (EngineDeps, Arc<ScriptedProvider>) {
    let provider = ScriptedProvider::new(script);
    let mut tools = ToolRegistry::with_builtins();
    tools.register(Arc::new(EchoTool)).unwrap();
    let mut all = json!({"permission": {"*": "allow"}});
    for (key, value) in config.as_object().unwrap() {
        all[key] = value.clone();
    }
    (deps(dir, provider.clone(), tools, all), provider)
}

async fn window(dir: &Path, deps: EngineDeps, provider: Arc<ScriptedProvider>) -> Window {
    let mut w = Window {
        handle: hae_core::spawn(deps),
        provider,
        dir: dir.to_path_buf(),
        id: String::new(),
        opened: Vec::new(),
    };
    // An unknown command is answered behind all that a start says.
    w.opened = w.command("no-such-command", "").await.before;
    w.id = (w.opened.iter())
        .find_map(|e| match e {
            AgentEvent::SessionStarted { session_id, .. } => Some(session_id.clone()),
            _ => None,
        })
        .unwrap();
    w
}

/// A new chat.
async fn new(dir: &Path, script: Vec<Reply>) -> Window {
    let (deps, provider) = setup(dir, script, json!({}));
    window(dir, deps, provider).await
}

/// The chat `id` again, in a new engine.
async fn again(dir: &Path, id: &str, script: Vec<Reply>) -> Window {
    let (mut deps, provider) = setup(dir, script, json!({}));
    deps.resume = Some(id.to_string());
    window(dir, deps, provider).await
}

/// A chat of `n` turns that only talk: "say 1" answered "said 1", and so on; `more` is scripted
/// behind them.
async fn talk(dir: &Path, n: usize, more: Vec<Reply>) -> Window {
    let mut script: Vec<Reply> = (1..=n).map(|i| text(&format!("said {i}"))).collect();
    script.extend(more);
    let mut w = new(dir, script).await;
    for i in 1..=n {
        w.turn(&format!("say {i}")).await;
    }
    w
}

impl Window {
    async fn send(&self, op: Op) {
        self.handle.ops.send(op).await.unwrap();
    }

    async fn turn(&mut self, input: &str) -> Vec<AgentEvent> {
        self.send(user(input)).await;
        self.finish().await
    }

    /// The events up to the end of a turn, each ask allowed once.
    async fn finish(&mut self) -> Vec<AgentEvent> {
        let mut events = Vec::new();
        loop {
            let event = recv(&mut self.handle).await;
            if let AgentEvent::PermissionRequested { request } = &event {
                self.send(Op::PermissionReply {
                    request_id: request.id.clone(),
                    reply: PermissionReply::Once,
                })
                .await;
            }
            let done = matches!(event, AgentEvent::TurnFinished { .. });
            events.push(event);
            if done {
                return events;
            }
        }
    }

    async fn command(&mut self, name: &str, args: &str) -> Answer {
        self.send(Op::Command {
            name: name.into(),
            args: args.into(),
        })
        .await;
        self.answer(name).await
    }

    async fn answer(&mut self, to: &str) -> Answer {
        let mut before = Vec::new();
        loop {
            match recv(&mut self.handle).await {
                AgentEvent::CommandReply {
                    name,
                    text,
                    is_error,
                    data,
                    ..
                } if name == to => {
                    return Answer {
                        text,
                        error: is_error,
                        data,
                        before,
                    };
                }
                event => before.push(event),
            }
        }
    }

    /// `--is` of turn `n`, as the list gives it.
    async fn is(&mut self, n: u32) -> String {
        let list = self.command("rewind", "").await.done();
        let turns = list.data["turns"].as_array().unwrap();
        let row = turns.iter().find(|t| t["n"] == n).unwrap();
        row["is"].as_str().unwrap().to_owned()
    }

    /// Back to before turn `n`, as a front end does it.
    async fn back(&mut self, n: u32, more: &str) -> Answer {
        let is = self.is(n).await;
        let args = format!("{n} --is {is} {more}");
        self.command("rewind", &args).await
    }

    fn saved(&self) -> Session {
        sessions(&self.dir).load(&self.id).unwrap()
    }

    /// The session file as it is.
    fn file(&self) -> Value {
        file(&self.dir, &self.id)
    }

    fn said(&self) -> Vec<String> {
        said(&self.saved().messages)
    }

    fn trace(&self) -> Vec<TraceRecord> {
        trace(&self.dir, &self.id)
    }

    fn journal(&self) -> Vec<journal::Line> {
        journal::read(&journal::journal_path(&self.dir, &self.id).unwrap())
    }

    fn checkpoints(&self) -> Checkpoints {
        Checkpoints::beside(&sessions(&self.dir))
    }

    fn redos(&self) -> Vec<Redo> {
        let redos = self.checkpoints().redos(&self.id).unwrap();
        redos.into_iter().map(|(_, r)| r).collect()
    }

    fn lines(&self) -> Vec<Line> {
        self.checkpoints().lines(&self.id).unwrap()
    }

    async fn close(self) -> String {
        self.send(Op::Shutdown).await;
        let mut handle = self.handle;
        // Its last events are read, so that it can end.
        while handle.events.recv().await.is_some() {}
        handle.task.await.unwrap();
        self.id
    }
}

fn user(text: &str) -> Op {
    Op::UserInput {
        text: text.into(),
        attachments: Vec::new(),
    }
}

fn file(dir: &Path, id: &str) -> Value {
    let path = dir.join("sessions").join(format!("{id}.json"));
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn trace(dir: &Path, id: &str) -> Vec<TraceRecord> {
    read_trace(&dir.join("traces").join(format!("{id}.jsonl")))
}

/// The first line of each message.
fn said(messages: &[Message]) -> Vec<String> {
    (messages.iter())
        .map(|m| match m {
            Message::System { content }
            | Message::User { content, .. }
            | Message::Tool { content, .. } => content.lines().next().unwrap_or("").to_owned(),
            Message::Assistant { content, .. } => content.clone().unwrap_or_default(),
        })
        .collect()
}

/// The numbers of the top-level turns of `records`.
fn turns(records: &[TraceRecord]) -> Vec<u32> {
    (records.iter())
        .filter_map(|r| match r {
            TraceRecord::Turn {
                turn, child: None, ..
            } => Some(*turn),
            _ => None,
        })
        .collect()
}

fn marks(records: &[TraceRecord]) -> usize {
    let mark =
        |r: &&TraceRecord| matches!(r, TraceRecord::Rewind { .. } | TraceRecord::Redo { .. });
    records.iter().filter(mark).count()
}

/// What a chat is, without what changes at each save.
fn chat(session: &Session) -> Value {
    let mut value = serde_json::to_value(session).unwrap();
    for key in ["updated_at", "went_back", "last_usage"] {
        value.as_object_mut().unwrap().remove(key);
    }
    value
}

/// Every file under `dir` but the knowledge store, with its bytes.
fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                if !path.ends_with("knowledge") {
                    folders.push(path);
                }
            } else {
                found.insert(path.clone(), std::fs::read(&path).unwrap());
            }
        }
    }
    found
}

fn copy(from: &Path, to: &Path) {
    for (path, bytes) in files(from) {
        let path = to.join(path.strip_prefix(from).unwrap());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
}

/// Nothing can be saved to the chat's file while the guard's folder stands where the temporary
/// file goes.
struct NoSave(PathBuf);

impl NoSave {
    fn of(w: &Window) -> Self {
        let path = (w.dir.join("sessions")).join(format!(".{}.json.tmp", w.id));
        std::fs::create_dir_all(path.join("in the way")).unwrap();
        Self(path)
    }
}

impl Drop for NoSave {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn undo_removes_the_last_turn_and_the_file_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = talk(dir.path(), 3, vec![]).await;
    assert_eq!(w.file()["format_version"], 2);
    let undone = w.command("undo", "").await.done();
    assert_eq!(
        undone.text,
        "Went back to before turn 3. 1 turn left this chat. No file had to be put back.\n\
         After this, Haecceity 0.3.1 and older cannot open this chat."
    );
    let went = undone.went();
    assert_eq!((went.turn, went.turns, went.redo), (3, 1, true));
    assert_eq!(went.editor.unwrap().text, "say 3");
    assert_eq!(w.said(), ["say 1", "said 1", "say 2", "said 2"]);
    let file = w.file();
    assert_eq!(
        (&file["format_version"], &file["went_back"]),
        (&json!(3), &json!(2))
    );
    assert_eq!(w.checkpoints().went_back(&w.id), Some(2));
    // The second time nothing is said of older versions.
    assert!(!w.command("undo", "").await.done().text.contains("0.3.1"));
}

#[tokio::test]
async fn going_back_to_before_turn_one_leaves_an_empty_chat_with_its_id() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = talk(dir.path(), 2, vec![text("new")]).await;
    let title = w.saved().title;
    assert!(title.is_some());
    w.back(1, "").await.done();
    let now = w.saved();
    assert_eq!((now.id.as_str(), &now.title), (w.id.as_str(), &title));
    assert!(now.messages.is_empty() && now.todos.is_empty());
    w.turn("another").await;
    assert_eq!(w.said(), ["another", "new"]);
    assert_eq!(w.saved().title, title);
}

#[tokio::test]
async fn a_steer_a_reminder_and_a_continuation_leave_with_their_turn() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = talk(dir.path(), 1, vec![]).await;
    let id = w.id.clone();
    w.command("undo", "").await.done();
    w.command("redo", "").await.done();
    w.close().await;
    // The second turn as a steered one is stored, with what the engine added to it.
    let store = sessions(dir.path());
    let mut session = store.load(&id).unwrap();
    let answer = |s: &str| Message::Assistant {
        content: Some(s.into()),
        reasoning: None,
        tool_calls: Vec::new(),
    };
    session.messages.extend([
        Message::user("do it"),
        answer("half"),
        Message::User {
            content: "only the parser".into(),
            attachments: Vec::new(),
            steer: true,
            typed: None,
        },
        answer("next I will"),
        Message::user("<system-reminder>\nYou described a next step.\n</system-reminder>"),
        answer("summary"),
        Message::user(
            "Continue if you have next steps, or stop and ask for clarification if you are unsure \
             how to proceed.",
        ),
        answer("done"),
    ]);
    store.save(&session).unwrap();
    let mut w = again(dir.path(), &id, vec![]).await;
    let list = w.command("rewind", "").await.done();
    assert_eq!(list.data["turns"].as_array().unwrap().len(), 2, "{list:?}");
    w.command("undo", "").await.done();
    assert_eq!(w.said(), ["say 1", "said 1"]);
}

#[tokio::test]
async fn the_check_refuses_a_list_that_is_old() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = talk(dir.path(), 3, vec![]).await;
    let is = w.is(2).await;
    w.command("rewind", "2 --is 00000000")
        .await
        .refused(OLD_LIST);
    // The check of another turn.
    w.command("rewind", &format!("3 --is {is}"))
        .await
        .refused(OLD_LIST);
    let none = w.command("rewind", "9").await;
    none.refused("This chat has 3 turns; turn 9 is not one of them.");
    // Going back and forth makes the list old too, though the chat reads the same.
    w.command("undo", "").await.done();
    w.command("redo", "").await.done();
    w.command("rewind", &format!("2 --is {is}"))
        .await
        .refused(OLD_LIST);
    assert_eq!(w.said().len(), 6);
}

#[tokio::test]
async fn a_list_made_before_a_new_turn_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = talk(dir.path(), 2, vec![text("said 3")]).await;
    let is = w.is(2).await;
    w.turn("say 3").await;
    w.command("rewind", &format!("2 --is {is}"))
        .await
        .refused(OLD_LIST);
    assert_eq!(w.said().len(), 6);
}

/// Waits in the tool `wait` until it is interrupted.
async fn waiting(dir: &Path, script: Vec<Reply>) -> Window {
    let mut all = vec![calls(&[("w", "wait", "{}")])];
    all.extend(script);
    let (mut deps, provider) = setup(dir, all, json!({}));
    let wait = Arc::new(WaitTool::default());
    deps.tools.register(wait.clone() as Arc<dyn Tool>).unwrap();
    let w = window(dir, deps, provider).await;
    w.send(user("first")).await;
    tokio::time::timeout(Duration::from_secs(20), async {
        while wait.token.lock().unwrap().is_none() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the turn runs");
    w
}

#[tokio::test]
async fn going_back_is_refused_while_a_turn_runs_and_is_not_queued() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = waiting(dir.path(), vec![]).await;
    for (name, args) in [
        ("undo", ""),
        ("redo", ""),
        ("retry", ""),
        ("rewind", "1 --is ab"),
    ] {
        w.command(name, args).await.refused(TURN_RUNS);
    }
    w.send(Op::Interrupt).await;
    w.finish().await;
    // Not queued: the turn that was cut is still there, until the person asks now.
    let list = w.command("rewind", "").await.done();
    assert_eq!(list.data["turns"].as_array().unwrap().len(), 1);
    let plan = w.command("rewind", "1").await.done();
    assert_eq!(plan.data["turns"], 1);
    w.command("undo", "").await.done();
    assert!(w.said().is_empty());
}

/// T135-001: the ledger is written after `TurnFinished`; as a pipe nobody reads yet, it holds the
/// engine there while the going back arrives.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn going_back_is_taken_once_the_turn_is_said_to_have_ended() {
    let dir = tempfile::tempdir().unwrap();
    let pipe = dir.path().join("ledger");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
    let (mut deps, provider) = setup(dir.path(), vec![text("said 1")], json!({}));
    deps.ledger = Some(hae_core::Ledger {
        path: pipe.clone(),
        mode: "tui".into(),
    });
    let mut w = window(dir.path(), deps, provider).await;
    w.turn("say 1").await;
    w.send(Op::Command {
        name: "undo".into(),
        args: String::new(),
    })
    .await;
    // From now the pipe is read, each time it is written, until the folder is gone.
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(500));
        while std::fs::read(&pipe).is_ok() {}
    });
    let answer = w.answer("undo").await;
    // The engine ends first: the pipe must still be there while it writes.
    w.close().await;
    answer.done();
}

#[tokio::test]
async fn going_back_is_refused_while_a_message_waits() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = talk(dir.path(), 1, vec![text("said 2")]).await;
    // In one go: the router has the message, and the engine may or may not have begun it.
    w.send(user("say 2")).await;
    w.send(Op::Command {
        name: "undo".into(),
        args: String::new(),
    })
    .await;
    let answer = w.answer("undo").await;
    assert!(
        answer.error && [WAITS, TURN_RUNS].contains(&answer.text.as_str()),
        "{answer:?}"
    );
    let ended = |e: &AgentEvent| matches!(e, AgentEvent::TurnFinished { .. });
    if !answer.before.iter().any(ended) {
        w.finish().await;
    }
    assert_eq!(w.said(), ["say 1", "said 1", "say 2", "said 2"]);
    w.command("undo", "").await.done();
}

#[tokio::test]
async fn redo_brings_back_exactly_what_left() {
    let dir = tempfile::tempdir().unwrap();
    let (deps, provider) = setup(
        dir.path(),
        vec![
            text("said 1"),
            calls(&[
                (
                    "t",
                    "todowrite",
                    r#"{"todos":[{"content":"a","status":"pending","priority":"high"}]}"#,
                ),
                ("w", "write", r#"{"filePath":"a.txt","content":"one\n"}"#),
            ]),
            text("said 2"),
        ],
        json!({}),
    );
    let mut w = window(dir.path(), deps, provider).await;
    w.turn("say 1").await;
    w.turn("say 2").await;
    settled(&w).await;
    let (before, journal, lines) = (w.saved(), w.journal(), w.lines());
    assert_eq!((before.todos.len(), lines.len()), (1, 1));
    assert!(!journal.is_empty());
    let written = dir.path().join("project/a.txt");
    w.command("undo", "").await.done();
    assert!(w.lines().is_empty() && w.saved().todos.is_empty());
    assert!(!written.exists());
    let back = w.command("redo", "").await.done();
    // RW4: `/redo` puts the turn's files back too, and says so.
    assert_eq!(back.text, "Brought back 1 turn and 1 file.");
    assert_eq!(std::fs::read_to_string(&written).unwrap(), "one\n");
    let went = back.went();
    assert_eq!((went.redone, went.turn, went.redo), (true, 2, false));
    assert_eq!(went.editor, None);
    let (_, shown, _) = loaded(&back.before).unwrap();
    assert_eq!(shown, before.messages);
    assert_eq!(chat(&w.saved()), chat(&before));
    assert_eq!((w.journal(), w.lines()), (journal, lines));
    assert_eq!(turns(&standing(w.trace())), [1, 2]);
    assert!(w.redos().is_empty());
    w.command("redo", "")
        .await
        .refused("Nothing to bring back.");
}

/// The knowledge core has stored every turn that ended: the list is answered behind it only when a
/// going-back waits, so the journal's own file is watched.
async fn settled(w: &Window) {
    let want = turns(&standing(w.trace())).len();
    for _ in 0..400 {
        let lines = w.journal();
        let has = |l: &&journal::Line| matches!(l, journal::Line::Turn { .. });
        if lines.iter().filter(has).count() >= want {
            // What the turn's end adds comes with its verdict, before the turn is said to be over.
            tokio::time::sleep(Duration::from_millis(50)).await;
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the journal has no line of turn {want}");
}

#[tokio::test]
async fn undo_twice_and_redo_twice_end_where_they_started() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = talk(dir.path(), 3, vec![]).await;
    let before = w.saved();
    w.command("undo", "").await.done();
    let second = w.command("undo", "").await.done();
    assert_eq!(second.went().turn, 2);
    assert_eq!(turns(&standing(w.trace())), [1]);
    let first = w.command("redo", "").await.done();
    assert_eq!((first.went().turn, first.went().redo), (2, true));
    assert_eq!(turns(&standing(w.trace())), [1, 2]);
    let last = w.command("redo", "").await.done();
    assert_eq!((last.went().turn, last.went().redo), (3, false));
    assert_eq!(chat(&w.saved()), chat(&before));
    let trace = w.trace();
    assert_eq!(
        (turns(&standing(trace.clone())), marks(&trace)),
        (vec![1, 2, 3], 4)
    );
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01";

/// A chat whose turns read the pictures `reads`, each named by its last byte.
async fn pictures(dir: &Path, reads: &[u8], more: Vec<Reply>) -> Window {
    let mut script = Vec::new();
    for n in reads {
        let args = json!({"filePath": format!("{n}.png")}).to_string();
        script.push(calls(&[("r", "read", &args)]));
        script.push(text("seen"));
    }
    script.extend(more);
    let model = json!({"model": "anthropic/claude-haiku-4-5", "providers": {"anthropic": {}}});
    let (deps, provider) = setup(dir, script, model);
    let mut w = window(dir, deps, provider).await;
    for n in reads {
        let bytes = [PNG, &[*n]].concat();
        std::fs::write(dir.join("project").join(format!("{n}.png")), bytes).unwrap();
        w.turn("look").await;
    }
    w
}

fn blobs(w: &Window) -> usize {
    std::fs::read_dir(w.dir.join("blobs").join(&w.id)).map_or(0, Iterator::count)
}

#[tokio::test]
async fn a_new_turn_empties_the_redo_stack_and_deletes_its_pictures() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = pictures(dir.path(), &[1, 2], vec![text("new")]).await;
    assert_eq!(blobs(&w), 2);
    w.command("undo", "").await.done();
    assert_eq!((blobs(&w), w.redos().len()), (2, 1), "Redo still needs it");
    w.turn("on").await;
    assert_eq!((blobs(&w), w.redos().len()), (1, 0));
    w.command("redo", "").await.refused(REDO_OVER);
}

#[tokio::test]
async fn a_picture_a_kept_message_names_is_not_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = pictures(dir.path(), &[1, 1], vec![text("new")]).await;
    assert_eq!(blobs(&w), 1);
    w.command("undo", "").await.done();
    w.turn("on").await;
    assert_eq!((blobs(&w), w.redos().len()), (1, 0));
}

#[tokio::test]
async fn the_twenty_first_going_back_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = talk(dir.path(), 22, vec![]).await;
    for _ in 0..MAX_REDO {
        w.command("undo", "").await.done();
    }
    let trace = w.trace();
    w.command("undo", "")
        .await
        .refused("You went back 20 times without sending a message. Send one, or /redo.");
    assert_eq!((w.said().len(), w.redos().len()), (4, MAX_REDO));
    assert_eq!(w.trace(), trace);
    w.command("redo", "").await.done();
}

#[tokio::test]
async fn the_next_turn_takes_the_number_that_left() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = talk(dir.path(), 3, vec![text("again"), text("more")]).await;
    w.back(2, "").await.done();
    w.turn("say it again").await;
    assert_eq!(turns(&w.trace()), [1, 2, 3, 2]);
    assert_eq!(turns(&standing(w.trace())), [1, 2]);
    // Also in the next engine, which reads the numbers from the file.
    let id = w.close().await;
    let mut w = again(dir.path(), &id, vec![text("more")]).await;
    w.turn("and more").await;
    assert_eq!(turns(&standing(w.trace())), [1, 2, 3]);
}

#[tokio::test]
async fn the_trace_keeps_the_records_and_standing_skips_them() {
    let dir = tempfile::tempdir().unwrap();
    let script = vec![
        calls(&[("a", "echo", r#"{"text":"kept"}"#)]),
        text("said 1"),
        calls(&[("b", "echo", r#"{"text":"left"}"#)]),
        text("said 2"),
    ];
    let mut w = new(dir.path(), script).await;
    w.turn("say 1").await;
    w.turn("say 2").await;
    let before = w.trace();
    w.command("undo", "").await.done();
    let after = w.trace();
    assert_eq!(after[..before.len()], before[..], "nothing is taken out");
    let Some(TraceRecord::Rewind {
        turn,
        from,
        cut,
        what,
        turns: count,
        ..
    }) = after.last()
    else {
        panic!("{after:?}");
    };
    assert_eq!(
        (*turn, *from, *cut, *what, *count),
        (1, 2, 4, RewindWhat::All, 1)
    );
    let calls: Vec<String> = (standing(after).into_iter())
        .filter_map(|r| match r {
            TraceRecord::Call { call_id, .. } => Some(call_id),
            _ => None,
        })
        .collect();
    assert_eq!(calls, ["a"]);
    let shown = w.command("trace", "").await.done().text;
    assert!(shown.contains("this turn left the chat"), "{shown}");
}

#[tokio::test]
async fn a_summary_after_going_back_lists_nothing_that_left() {
    let dir = tempfile::tempdir().unwrap();
    let write = |id: &str, path: &str| {
        let args = json!({"filePath": path, "content": "x\n"}).to_string();
        calls(&[(id, "write", args.as_str())])
    };
    let script = vec![
        write("a", "kept.txt"),
        text("said 1"),
        write("b", "went.txt"),
        text("said 2"),
        text("the summary"),
    ];
    for report_only in [false, true] {
        // With `verify.trace` off the records are in memory only.
        let dir = dir.path().join(report_only.to_string());
        let config = json!({"verify": {"trace": !report_only}});
        let script = script_again(&script);
        let (deps, provider) = setup(&dir, script, config);
        let mut w = window(&dir, deps, provider).await;
        w.turn("say 1").await;
        w.turn("say 2").await;
        w.command("undo", "").await.done();
        w.send(Op::Compact).await;
        w.command("no-such-command", "").await;
        let session = w.saved();
        let summary = &said_whole(&session.messages[session.summary_index.unwrap()]);
        assert!(summary.starts_with("the summary"), "{summary}");
        assert!(summary.contains("kept.txt"), "{summary}");
        assert!(!summary.contains("went.txt"), "{summary}");
    }
}

fn script_again(script: &[Reply]) -> Vec<Reply> {
    (script.iter())
        .map(|r| match r {
            Reply::Events(events) => Reply::Events(events.clone()),
            _ => unreachable!(),
        })
        .collect()
}

fn said_whole(message: &Message) -> String {
    match message {
        Message::Assistant { content, .. } => content.clone().unwrap(),
        other => panic!("{other:?}"),
    }
}

/// Turn numbers and message places of the journal's lines that name a turn's start.
fn journal_turns(lines: &[journal::Line]) -> Vec<(u32, u32)> {
    (lines.iter())
        .filter_map(|l| match l {
            journal::Line::Turn { turn, message } => Some((*turn, *message)),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn the_journal_has_no_line_of_a_turn_that_left() {
    let dir = tempfile::tempdir().unwrap();
    let script = (1..=4).map(|i| text(&format!("said {i}"))).collect();
    let (deps, provider) = setup(dir.path(), script, json!({}));
    let mut w = window(dir.path(), deps, provider).await;
    for i in 1..=3 {
        w.turn(&format!("say {i}")).await;
    }
    // No waiting: going back does that itself.
    w.back(2, "").await.done();
    assert_eq!(journal_turns(&w.journal()), [(1, 0)]);
    w.turn("say 2 again").await;
    settled(&w).await;
    assert_eq!(journal_turns(&w.journal()), [(1, 0), (2, 2)]);
}

#[tokio::test]
async fn a_full_journal_is_written_again_after_going_back() {
    let dir = tempfile::tempdir().unwrap();
    let script = (1..=3).map(|i| text(&format!("said {i}"))).collect();
    let (deps, provider) = setup(dir.path(), script, json!({}));
    let mut w = window(dir.path(), deps, provider).await;
    w.turn("say 1").await;
    w.turn("say 2").await;
    settled(&w).await;
    // Filled to its limit by the second turn.
    let path = journal::journal_path(dir.path(), &w.id).unwrap();
    let mut text = std::fs::read_to_string(&path).unwrap();
    let filler = serde_json::to_string(&journal::Line::Change {
        turn: 2,
        seq: 1,
        path: "x".repeat(4000),
        kind: hae_knowledge::ChangeKind::Edited,
        hunks: vec![],
    })
    .unwrap();
    while text.len() < 8 * 1024 * 1024 {
        text += &filler;
        text += "\n";
    }
    std::fs::write(&path, text).unwrap();
    w.command("undo", "").await.done();
    assert!(std::fs::metadata(&path).unwrap().len() < 100_000);
    w.turn("say 2 again").await;
    settled(&w).await;
    assert_eq!(journal_turns(&w.journal()), [(1, 0), (2, 2)]);
}

/// Four turns with a compaction after the second and after the third.
async fn compacted(dir: &Path) -> Window {
    let script = [
        "said 1",
        "said 2",
        "summary 1",
        "said 3",
        "summary 2",
        "said 4",
    ];
    let mut w = new(dir, script.into_iter().map(text).collect()).await;
    for i in 1..=4 {
        w.turn(&format!("say {i}")).await;
        if i == 2 || i == 3 {
            w.send(Op::Compact).await;
            w.command("no-such-command", "").await;
        }
    }
    w
}

#[tokio::test]
async fn going_back_past_a_compaction_uses_the_summary_before_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = compacted(dir.path()).await;
    let before = w.saved();
    assert_eq!(
        (&before.summaries[..], before.summary_index),
        (&[4, 7][..], Some(7))
    );
    // Turn 4 leaves; the second summary was written before it and stays.
    w.command("undo", "").await.done();
    assert_eq!(w.saved().summary_index, Some(7));
    // Turn 3 leaves with the summary behind it.
    w.command("undo", "").await.done();
    let now = w.saved();
    assert_eq!((&now.summaries[..], now.summary_index), (&[4][..], Some(4)));
    w.command("redo", "").await.done();
    w.command("redo", "").await.done();
    assert_eq!(chat(&w.saved()), chat(&before));
    w.command("undo", "").await.done();
    w.command("undo", "").await.done();
    w.provider.push(text("new"));
    w.turn("on").await;
    let request = w.provider.requests().pop().unwrap();
    let sent = said(&request.messages);
    assert!(sent.iter().any(|m| m.starts_with("summary 1")), "{sent:?}");
    assert!(
        !sent
            .iter()
            .any(|m| m == "say 2" || m.starts_with("summary 2")),
        "{sent:?}"
    );
}

#[tokio::test]
async fn going_back_past_the_only_summary_gives_the_whole_history() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = compacted(dir.path()).await;
    w.back(2, "").await.done();
    let now = w.saved();
    assert_eq!((now.summaries.len(), now.summary_index), (0, None));
    w.provider.push(text("new"));
    w.turn("on").await;
    let sent = said(&w.provider.requests().pop().unwrap().messages);
    assert_eq!(sent[1..], ["say 1", "said 1", "on"]);
}

#[tokio::test]
async fn a_chat_compacted_before_0_3_2_goes_back_with_no_summary() {
    let dir = tempfile::tempdir().unwrap();
    let w = compacted(dir.path()).await;
    let id = w.close().await;
    let store = sessions(dir.path());
    let mut old = store.load(&id).unwrap();
    old.summaries.clear();
    store.save(&old).unwrap();
    let mut w = again(dir.path(), &id, vec![]).await;
    // Its last summary is known and stays while its place does.
    w.command("undo", "").await.done();
    assert_eq!(w.saved().summary_index, Some(7));
    // The one before is not.
    w.command("undo", "").await.done();
    assert_eq!(w.saved().summary_index, None);
}

#[tokio::test]
async fn the_todo_list_is_the_one_of_the_last_kept_call() {
    let dir = tempfile::tempdir().unwrap();
    let list = |id: &str, what: &str| {
        let todos = json!({"todos": [{"content": what, "status": "pending", "priority": "high"}]});
        calls(&[(id, "todowrite", todos.to_string().as_str())])
    };
    let script = vec![
        list("a", "first"),
        text("said 1"),
        list("b", "second"),
        text("said 2"),
    ];
    let mut w = new(dir.path(), script).await;
    w.turn("say 1").await;
    w.turn("say 2").await;
    let what =
        |w: &Window| -> Vec<String> { w.saved().todos.into_iter().map(|t| t.content).collect() };
    assert_eq!(what(&w), ["second"]);
    let undone = w.command("undo", "").await.done();
    assert_eq!(what(&w), ["first"]);
    assert!(
        undone.before.iter().any(
            |e| matches!(e, AgentEvent::TodosUpdated { todos } if todos[0].content == "first")
        )
    );
    w.command("undo", "").await.done();
    assert!(what(&w).is_empty());
}

#[tokio::test]
async fn tokens_spent_stay_counted() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = talk(dir.path(), 3, vec![]).await;
    let before: Usage = w.saved().total_usage;
    assert_eq!(before.total_tokens, 300);
    let undone = w.back(1, "").await.done();
    let now = w.saved();
    assert_eq!((now.total_usage, now.last_usage.total_tokens), (before, 0));
    assert!(
        undone.before.iter().any(
            |e| matches!(e, AgentEvent::UsageUpdated { usage, .. } if usage.total_tokens == 0)
        )
    );
}

#[tokio::test]
async fn session_loaded_carries_went_back_and_the_same_id() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = talk(dir.path(), 2, vec![]).await;
    let undone = w.command("undo", "").await.done();
    let (id, messages, went) = loaded(&undone.before).unwrap();
    assert_eq!(id, w.id);
    assert_eq!(said(messages), ["say 1", "said 1"]);
    assert_eq!(went, Some(&undone.went()));
    // An `/resume` carries none.
    w.send(Op::LoadSession { id: w.id.clone() }).await;
    let opened = w.command("no-such-command", "").await.before;
    assert_eq!(loaded(&opened).unwrap().2, None);
}

#[tokio::test]
async fn no_session_start_hook_runs() {
    let dir = tempfile::tempdir().unwrap();
    let config =
        json!({"hooks": {"s": {"event": "session_start", "command": "echo x >> ../started"}}});
    let (deps, provider) = setup(dir.path(), vec![text("said 1")], config);
    let mut w = window(dir.path(), deps, provider).await;
    w.turn("say 1").await;
    let started = || std::fs::read_to_string(dir.path().join("started")).unwrap();
    assert_eq!(started(), "x\n");
    w.command("undo", "").await.done();
    w.command("redo", "").await.done();
    assert_eq!(started(), "x\n");
}

#[tokio::test]
async fn the_always_approvals_and_the_mode_stay() {
    let dir = tempfile::tempdir().unwrap();
    let ask = || calls(&[("a", "ask", r#"{"pattern":"x"}"#)]);
    let script = vec![ask(), text("said 1"), ask(), text("said 2")];
    let (mut deps, provider) = setup(dir.path(), script, json!({"permission": {"ask": "ask"}}));
    deps.tools.register(Arc::new(AskTool)).unwrap();
    let mut w = window(dir.path(), deps, provider).await;
    w.send(user("say 1")).await;
    let request_id = loop {
        if let AgentEvent::PermissionRequested { request } = recv(&mut w.handle).await {
            break request.id;
        }
    };
    let reply = PermissionReply::Always;
    w.send(Op::PermissionReply { request_id, reply }).await;
    w.finish().await;
    w.command("mode", "auto").await.done();
    w.command("undo", "").await.done();
    let mode = w.command("mode", "").await.done();
    assert!(mode.text.contains("auto"), "{mode:?}");
    w.command("mode", "manual").await.done();
    let events = w.turn("again").await;
    let asked = |e: &AgentEvent| matches!(e, AgentEvent::PermissionRequested { .. });
    assert!(!events.iter().any(asked), "{events:?}");
}

#[tokio::test]
async fn plan_mode_does_not_stop_going_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = talk(dir.path(), 2, vec![]).await;
    w.send(Op::SetMode {
        mode: PermissionMode::Plan,
        approve: None,
    })
    .await;
    w.command("undo", "").await.done();
    assert_eq!(w.said().len(), 2);
    w.command("redo", "").await.done();
    assert_eq!(w.said().len(), 4);
}

/// A chat whose second turn wrote `a.txt`.
async fn wrote(dir: &Path) -> Window {
    let script = vec![
        text("said 1"),
        calls(&[("w", "write", r#"{"filePath":"a.txt","content":"two\n"}"#)]),
        text("said 2"),
    ];
    let mut w = new(dir, script).await;
    std::fs::write(dir.join("project/a.txt"), "one\n").unwrap();
    w.provider_read().await;
    w
}

impl Window {
    async fn provider_read(&mut self) {
        self.turn("say 1").await;
        self.turn("say 2").await;
    }
}

#[tokio::test]
async fn the_chat_only_form_touches_no_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = wrote(dir.path()).await;
    let project = dir.path().join("project");
    let before = files(&project);
    let undone = w.back(2, "--chat").await.done();
    assert!(
        undone.text.contains("The files were not touched."),
        "{undone:?}"
    );
    assert_eq!(files(&project), before);
    // The copies are Redo's now.
    assert_eq!((w.said().len(), w.lines().len()), (2, 0));
    assert_eq!(w.redos()[0].lines.len(), 1);
    w.command("redo", "").await.done();
    assert_eq!((files(&project), w.lines().len()), (before, 1));
}

#[tokio::test]
async fn the_files_only_form_keeps_format_2() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = wrote(dir.path()).await;
    let before = w.file();
    let went = w.back(2, "--files").await.done().went();
    assert_eq!(
        (went.what, went.turns, went.editor),
        (RewindWhat::Files, 0, None)
    );
    assert_eq!(w.file(), before);
    assert_eq!(before["format_version"], 2);
    assert!(
        w.lines().is_empty(),
        "a second time finds nothing to put back"
    );
    assert_eq!(turns(&standing(w.trace())), [1, 2]);
    w.command("redo", "").await.done();
    assert_eq!((w.lines().len(), w.file()), (1, before));
}

/// `hae run`, an auto slot and an editor are engines nobody drives.
#[tokio::test]
async fn a_headless_run_an_auto_slot_a_child_of_a_session_and_an_editor_cannot_go_back() {
    cannot(false, "only a person can use it").await;
    // The mark is this process's environment: the same test program, as a session's child.
    let run = tokio::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "marked_child_cannot_go_back", "--ignored"])
        .env(hae_protocol::UNDER_SESSION, "1")
        .output()
        .await
        .unwrap();
    let out = String::from_utf8_lossy(&run.stdout);
    assert!(run.status.success() && out.contains("1 passed"), "{out}");
}

#[tokio::test]
#[ignore = "run by the test above, with the mark set"]
async fn marked_child_cannot_go_back() {
    if std::env::var_os(hae_protocol::UNDER_SESSION).is_some() {
        cannot(true, "a Haecceity session started this engine").await;
    }
}

async fn cannot(person: bool, why: &str) {
    let dir = tempfile::tempdir().unwrap();
    let (mut deps, provider) = setup(dir.path(), vec![text("said 1")], json!({}));
    deps.config_write = person;
    deps.trust_screen = person;
    let mut w = window(dir.path(), deps, provider).await;
    w.turn("say 1").await;
    let before = files(dir.path());
    for (name, args) in [
        ("undo", ""),
        ("redo", ""),
        ("retry", ""),
        ("rewind", ""),
        ("rewind", "1"),
        ("rewind", "1 --files"),
        ("rewind", "1 --is 00000000"),
    ] {
        let answer = w.command(name, args).await;
        assert!(
            answer.error && answer.text.contains(why),
            "/{name} {args}: {answer:?}"
        );
    }
    assert_eq!(files(dir.path()), before);
}

/// The text of a command, a snippet, a model's call or its answer is never the person's `/undo`.
#[tokio::test]
async fn no_command_and_no_tool_leads_to_going_back() {
    let dir = tempfile::tempdir().unwrap();
    let names = ["rewind", "undo", "redo", "retry"];
    let mut script = vec![text("/undo")];
    script.push(calls(&names.map(|n| (n, n, "{}"))));
    script.extend([text("/rewind 1"), text("done")]);
    let config = json!({"command": {"back": {"template": "/undo"}}});
    let (deps, provider) = setup(dir.path(), script, config);
    let mut w = window(dir.path(), deps, provider).await;
    w.turn("say /undo").await;
    w.turn("go back").await;
    w.send(Op::RunCommand {
        name: "back".into(),
        arguments: String::new(),
        attachments: Vec::new(),
    })
    .await;
    w.finish().await;
    assert_eq!(turns(&standing(w.trace())), [1, 2, 3]);
    assert_eq!(marks(&w.trace()), 0);
    let request = w.provider.requests().pop().unwrap();
    let offered: Vec<&str> = request.tools.iter().map(|t| t.name.as_str()).collect();
    assert!(
        !offered.is_empty() && !names.iter().any(|n| offered.contains(n)),
        "{offered:?}"
    );
}

/// `[R1]`: 0.3.1 does not open the file (`session_format.rs` has its check). What it would read, were
/// the number the old one, is a chat that ends earlier and nothing it does not know how to read.
#[tokio::test]
async fn a_0_3_1_reader_of_the_cut_file_reads_a_shorter_chat() {
    #[derive(serde::Deserialize)]
    struct Of031 {
        format_version: u32,
        id: String,
        messages: Vec<Value>,
        #[serde(default)]
        summary_index: Option<usize>,
    }
    let dir = tempfile::tempdir().unwrap();
    let mut w = compacted(dir.path()).await;
    w.back(3, "").await.done();
    let old: Of031 = serde_json::from_value(w.file()).unwrap();
    assert_eq!((old.format_version, old.id), (3, w.id.clone()));
    assert_eq!((old.messages.len(), old.summary_index), (5, Some(4)));
}

/// The state of a chat of three turns when a crash stopped `/rewind 2` after its record was written:
/// `cut` or not. The folder is `dir`; returns the chat's id.
async fn stopped(dir: &Path, cut: bool) -> String {
    let script = (1..=3).map(|i| text(&format!("said {i}"))).collect();
    let (deps, provider) = setup(dir, script, json!({}));
    let mut w = window(dir, deps, provider).await;
    for i in 1..=3 {
        w.turn(&format!("say {i}")).await;
    }
    settled(&w).await;
    let id = w.close().await;
    // The same chat went back, in a copy.
    let other = tempfile::tempdir().unwrap();
    copy(dir, other.path());
    let (mut deps, provider) = setup(other.path(), vec![], json!({}));
    deps.resume = Some(id.to_string());
    let mut w = window(other.path(), deps, provider).await;
    w.back(2, "").await.done();
    let mut redo = w.redos().remove(0);
    let after = w.saved();
    w.close().await;
    // Of it the crash left the record and, after the save, the cut chat.
    redo.state = RedoState::Started;
    let checkpoints = Checkpoints::beside(&sessions(dir));
    checkpoints.set_redo(&id, 1, &redo).unwrap();
    let mut session = sessions(dir).load(&id).unwrap();
    session.went_back = 1;
    sessions(dir)
        .save(if cut { &after } else { &session })
        .unwrap();
    id
}

#[tokio::test]
async fn a_crash_after_the_cut_is_finished_at_the_next_start() {
    let dir = tempfile::tempdir().unwrap();
    let id = stopped(dir.path(), true).await;
    assert_eq!(turns(&standing(trace(dir.path(), &id))), [1, 2, 3]);
    let mut w = again(dir.path(), &id, vec![text("new")]).await;
    let said_it = "Going back to before turn 2 had not finished last time. It is finished now.";
    assert!(errors(&w.opened).contains(&said_it), "{:?}", w.opened);
    assert_eq!(turns(&standing(w.trace())), [1]);
    assert_eq!(journal_turns(&w.journal()), [(1, 0)]);
    assert_eq!(w.redos()[0].state, RedoState::Done);
    assert_eq!(w.checkpoints().went_back(&id), Some(2));
    // Said and done once.
    w.close().await;
    let mut other = again(dir.path(), &id, vec![text("new")]).await;
    assert!(errors(&other.opened).is_empty(), "{:?}", other.opened);
    assert_eq!(marks(&other.trace()), 1);
    other.command("redo", "").await.done();
    assert_eq!(turns(&standing(other.trace())), [1, 2, 3]);
    assert_eq!(journal_turns(&other.journal()), [(1, 0), (2, 2), (3, 4)]);
    assert_eq!(other.said().len(), 6);
    w = other;
    w.close().await;
}

/// The crash may also have been after the trace's record: there is no second one.
#[tokio::test]
async fn a_crash_after_the_traces_record_writes_no_second_one() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = talk(dir.path(), 3, vec![]).await;
    w.command("undo", "").await.done();
    w.command("undo", "").await.done();
    let mut redo = w.redos().remove(1);
    let id = w.close().await;
    redo.state = RedoState::Started;
    let checkpoints = Checkpoints::beside(&sessions(dir.path()));
    checkpoints.set_redo(&id, 2, &redo).unwrap();
    let mut w = again(dir.path(), &id, vec![]).await;
    assert_eq!(errors(&w.opened).len(), 1, "{:?}", w.opened);
    assert_eq!(marks(&w.trace()), 2);
    // A redo that stopped after its save: the turns are in the chat and the record is not gone.
    let before = w.trace();
    w.command("redo", "").await.done();
    assert_eq!(marks(&w.trace()), 3);
    let id = w.close().await;
    for with_mark in [true, false] {
        redo.state = RedoState::Done;
        checkpoints.set_redo(&id, 2, &redo).unwrap();
        if !with_mark {
            let path = dir.path().join("traces").join(format!("{id}.jsonl"));
            let text = std::fs::read_to_string(&path).unwrap();
            let kept: Vec<&str> = text.lines().take(before.len() + 1).collect();
            std::fs::write(&path, kept.join("\n") + "\n").unwrap();
        }
        let w = again(dir.path(), &id, vec![]).await;
        assert_eq!(
            errors(&w.opened),
            ["Bringing back turn 2 had not finished last time. It is finished now."]
        );
        assert_eq!((marks(&w.trace()), w.redos().len()), (3, 1));
        assert_eq!(turns(&standing(w.trace())), [1, 2]);
        w.close().await;
    }
}

#[tokio::test]
async fn a_crash_after_the_record_and_before_the_save_is_said_at_the_next_start() {
    let dir = tempfile::tempdir().unwrap();
    let id = stopped(dir.path(), false).await;
    let before = files(&dir.path().join("sessions"));
    let mut w = again(dir.path(), &id, vec![]).await;
    assert_eq!(errors(&w.opened), [HELD_2]);
    // Nothing was done to it.
    assert_eq!(turns(&standing(w.trace())), [1, 2, 3]);
    assert_eq!(w.said().len(), 6);
    assert_eq!(files(&dir.path().join("sessions")).len(), before.len());
    // The list says so too, also in a front end that has just opened it.
    let list = w.command("rewind", "").await.done();
    assert_eq!(list.data["interrupted"]["turn"], 2);
    assert!(list.text.starts_with(HELD_2), "{list:?}");
}

#[tokio::test]
async fn a_crash_before_the_cut_holds_the_chat_until_the_person_chooses() {
    for choice in ["redo", "rewind"] {
        let dir = tempfile::tempdir().unwrap();
        let id = stopped(dir.path(), false).await;
        let mut w = again(dir.path(), &id, vec![text("new")]).await;
        // Another turn is no answer to it.
        w.command("undo", "").await.refused(HELD_2);
        w.back(3, "").await.refused(HELD_2);
        let (args, left) = match choice {
            "redo" => ("", 6),
            _ => ("2", 2),
        };
        w.command(choice, args).await.done();
        assert_eq!(w.said().len(), left);
        w.turn("on").await;
        assert_eq!(w.said().len(), left + 2, "{choice}");
        w.close().await;
        let w = again(dir.path(), &id, vec![]).await;
        assert!(errors(&w.opened).is_empty(), "{:?}", w.opened);
    }
}

#[tokio::test]
async fn a_message_does_not_settle_a_record_that_says_started() {
    let dir = tempfile::tempdir().unwrap();
    let id = stopped(dir.path(), false).await;
    let mut w = again(dir.path(), &id, vec![text("never")]).await;
    let redos = w.redos();
    let refused = w.turn("on").await;
    assert_eq!(errors(&refused), [HELD_2]);
    assert!(matches!(finish_reason(&refused), TurnEnd::Failed { .. }));
    w.send(Op::Compact).await;
    let compact = w.command("no-such-command", "").await;
    assert_eq!(errors(&compact.before), [HELD_2]);
    assert_eq!((w.redos(), w.said().len()), (redos, 6));
    assert!(w.provider.requests().is_empty());
}

#[tokio::test]
async fn settle_renames_the_redo_folder_first() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = pictures(dir.path(), &[1, 2], vec![]).await;
    w.command("undo", "").await.done();
    let id = w.close().await;
    // A crash right after the rename: Redo is over, and the picture is still there.
    let folder = dir.path().join("checkpoints").join(&id);
    std::fs::rename(folder.join("redo"), folder.join("redo.gone")).unwrap();
    let mut w = again(dir.path(), &id, vec![]).await;
    assert!(!folder.join("redo.gone").exists());
    assert_eq!(blobs(&w), 1);
    w.command("redo", "")
        .await
        .refused("Nothing to bring back.");
}

#[tokio::test]
async fn the_first_going_back_writes_the_mark_before_anything_else() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = talk(dir.path(), 2, vec![]).await;
    let messages = w.saved().messages;
    // It cannot be written: nothing happens.
    let before = files(dir.path());
    {
        let _guard = NoSave::of(&w);
        let refused = w.command("undo", "").await;
        assert!(refused.error, "{refused:?}");
        assert!(
            refused.text.starts_with("Nothing was changed: "),
            "{refused:?}"
        );
    }
    assert_eq!(files(dir.path()), before);
    // The record that comes after it cannot be: nothing changed, so the mark is taken back too
    // (T129-002).
    let mode = |m| std::fs::set_permissions(dir.path(), Permissions::from_mode(m)).unwrap();
    assert!(!dir.path().join("checkpoints").exists());
    mode(0o500);
    let refused = w.command("undo", "").await;
    mode(0o700);
    assert!(refused.error, "{refused:?}");
    let file = w.file();
    assert_eq!(
        (&file["format_version"], &file["went_back"]),
        (&json!(2), &Value::Null)
    );
    assert_eq!(w.saved().messages, messages);
    assert_eq!(marks(&w.trace()), 0);
    w.command("undo", "").await.done();
    assert_eq!(w.said().len(), 2);
}

#[tokio::test]
async fn the_session_is_saved_before_the_trace_voids_its_turns() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = talk(dir.path(), 3, vec![]).await;
    w.command("undo", "").await.done();
    w.command("redo", "").await.done();
    let (before, trace) = (w.saved(), w.trace());
    {
        // The mark is there; the save that fails is the cut's.
        let _guard = NoSave::of(&w);
        let refused = w.command("undo", "").await;
        assert!(refused.error, "{refused:?}");
        assert!(
            refused.text.starts_with("Nothing was changed: "),
            "{refused:?}"
        );
        assert!(loaded(&refused.before).is_none());
    }
    assert_eq!((w.saved(), w.trace(), w.redos()), (before, trace, vec![]));
    w.command("undo", "").await.done();
    assert_eq!(turns(&standing(w.trace())), [1, 2]);
}

#[tokio::test]
async fn a_second_engine_does_not_save_over_a_chat_taken_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = talk(dir.path(), 3, vec![]).await;
    let mut b = again(dir.path(), &a.id, vec![text("lost")]).await;
    a.back(2, "").await.done();
    let taken = a.file();
    // Neither its message nor a setting is saved, and it is said once.
    b.send(Op::SetTitle { title: "b".into() }).await;
    let first = b.command("no-such-command", "").await;
    assert_eq!(errors(&first.before), [ELSEWHERE]);
    let events = b.turn("on").await;
    assert!(matches!(finish_reason(&events), TurnEnd::Failed { message } if message == ELSEWHERE));
    b.command("undo", "").await.refused(ELSEWHERE);
    b.command("redo", "").await.refused(ELSEWHERE);
    b.close().await;
    assert_eq!(a.file(), taken);
    a.command("redo", "").await.done();
    assert_eq!(a.said().len(), 6);
}

#[tokio::test]
async fn redo_is_refused_when_the_chat_on_disk_changed() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = talk(dir.path(), 2, vec![]).await;
    w.command("undo", "").await.done();
    // Another window opened the shorter chat and went on in it.
    let store = sessions(dir.path());
    let mut other = store.load(&w.id).unwrap();
    other.messages.push(Message::user("from there"));
    store.save(&other).unwrap();
    w.command("redo", "").await.refused(REDO_OVER);
    assert_eq!(w.said(), ["say 1", "said 1", "from there"]);
    assert_eq!(w.redos().len(), 1);
}

#[tokio::test]
async fn forget_finds_the_subagents_of_turns_that_left() {
    let dir = tempfile::tempdir().unwrap();
    let task = r#"{"description":"look","prompt":"Find where the parser is in this project and report its path and line.","subagent_type":"explore"}"#;
    let script = vec![
        text("said 1"),
        calls(&[("t", "task", task)]),
        text("the child's answer"),
        text("said 2"),
    ];
    let (deps, provider) = setup(dir.path(), script, json!({"subagents": {"explore": "on"}}));
    let mut w = window(dir.path(), deps, provider).await;
    w.turn("say 1").await;
    w.turn("say 2").await;
    let child = (w.trace().iter())
        .find_map(|r| match r {
            TraceRecord::Subagent { session, .. } => Some(session.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{:?}", w.saved().messages));
    let spill = dir.path().join("spill").join(&child);
    std::fs::create_dir_all(&spill).unwrap();
    std::fs::write(spill.join("out"), "its long output").unwrap();
    w.command("undo", "").await.done();
    assert!(spill.exists(), "Redo may bring it back");
    let id = w.close().await;
    let other = tempfile::tempdir().unwrap();
    copy(dir.path(), other.path());
    // The next message drops it for good.
    let mut w = again(other.path(), &id, vec![text("new")]).await;
    w.turn("on").await;
    assert!(!other.path().join("spill").join(&child).exists());
    // Or the chat is forgotten from another one, while its turn is only taken back.
    let mut w = new(dir.path(), vec![text("ok")]).await;
    w.turn("another chat").await;
    w.command("knowledge", &format!("forget {id} --yes"))
        .await
        .done();
    assert!(!spill.exists());
}

#[tokio::test]
async fn a_branch_of_a_gone_back_chat_is_format_2() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = talk(dir.path(), 2, vec![]).await;
    w.command("undo", "").await.done();
    let branched = w.command("branch", "").await.done();
    let (id, ..) = loaded(&branched.before)
        .map(|(id, m, _)| (id.to_owned(), m.len()))
        .unwrap_or_default();
    let id = match id.is_empty() {
        false => id,
        // The switch comes behind the reply.
        true => {
            let after = w.command("no-such-command", "").await.before;
            loaded(&after).unwrap().0.to_owned()
        }
    };
    assert_ne!(id, w.id);
    assert_eq!(file(dir.path(), &id)["format_version"], 2);
    assert_eq!(w.file()["format_version"], 3);
}

/// The plan before anything is done: what ran, what reached outside, and how to go on.
#[tokio::test]
async fn the_plan_names_what_going_back_does_not_undo() {
    let dir = tempfile::tempdir().unwrap();
    let script = vec![
        text("said 1"),
        calls(&[(
            "b",
            "bash",
            r#"{"command":"echo hi > made.txt","description":"x"}"#,
        )]),
        text("said 2"),
    ];
    let mut w = new(dir.path(), script).await;
    w.turn("say 1").await;
    w.turn("say 2").await;
    let before = files(&dir.path().join("sessions"));
    let plan = w.command("rewind", "2").await.done();
    for words in [
        "Go back to before turn 2: \"say 2\"",
        "1 turn leaves this chat.",
        "After this, Haecceity 0.3.1 and older cannot open this chat.",
        "Haecceity saw these files change while commands ran (1):\n  made.txt",
        "Commands that ran (1):\n  echo hi > made.txt",
        "Redo brings all of it back until you send the next message.",
    ] {
        assert!(plan.text.contains(words), "{words}\n{}", plan.text);
    }
    let json = w.command("rewind", "2 --json").await.done();
    assert_eq!(
        serde_json::from_str::<Value>(&json.text).unwrap(),
        json.data
    );
    assert_eq!(files(&dir.path().join("sessions")), before);
}
