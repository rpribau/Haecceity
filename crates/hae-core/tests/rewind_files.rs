//! RW4 (docs/design/REWIND.md §5.4, §5.5, R2): the files of a going-back, through the engine: what
//! is put back, what is left and why, what a planted record or a link cannot do, `/redo`, a crash
//! half-way, and the sweep. Every folder is temporary; no model is contacted.
#![cfg(unix)]

mod common;

use std::collections::BTreeMap;
use std::fs::Permissions;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use common::*;
use hae_core::checkpoints::{Checkpoints, Line, MAX_AGE, MAX_CHAT, MAX_FILE, Redo, RedoState};
use hae_core::{EngineHandle, Session, SessionStore};
use hae_protocol::{
    AgentEvent, BackHow, LeftWhy, Message, Op, PermissionMode, PermissionReply, RewindPlan,
    WentBack,
};
use hae_tools::ToolRegistry;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const OLD_PLAN: &str = "The files changed since they were shown. Look again.";

fn hash(bytes: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn write(path: &str, content: &str) -> Reply {
    let args = json!({"filePath": path, "content": content}).to_string();
    calls(&[("w", "write", &args)])
}

fn bash(command: &str) -> Reply {
    let args = json!({"command": command, "description": "x"}).to_string();
    calls(&[("b", "bash", &args)])
}

/// A turn that writes `path`.
fn edits(path: &str, content: &str) -> Vec<Reply> {
    vec![write(path, content), text("done")]
}

/// Nothing asks.
fn free() -> Value {
    json!({"permission": {"*": "allow"}})
}

struct Chat {
    handle: EngineHandle,
    dir: PathBuf,
    id: String,
    opened: Vec<AgentEvent>,
    /// Each event since the last command.
    events: Vec<AgentEvent>,
}

impl Chat {
    /// An engine on `dir`, whose project has `files`; `id`: the chat to open again.
    async fn open(dir: &Path, config: Value, script: Vec<Reply>, id: Option<&str>) -> Self {
        let provider = ScriptedProvider::new(script);
        let mut deps = deps(dir, provider, ToolRegistry::with_builtins(), config);
        deps.resume = id.map(str::to_owned);
        deps.trust_state_dir = Some(dir.join("state"));
        let mut chat = Self {
            handle: hae_core::spawn_with_mode(deps, PermissionMode::Manual, false),
            dir: dir.to_path_buf(),
            id: String::new(),
            opened: Vec::new(),
            events: Vec::new(),
        };
        chat.command("no-such-command", "").await;
        chat.opened = std::mem::take(&mut chat.events);
        chat.id = (chat.opened.iter())
            .find_map(|e| match e {
                AgentEvent::SessionStarted { session_id, .. } => Some(session_id.clone()),
                _ => None,
            })
            .unwrap();
        chat
    }

    /// A new chat that nothing asks in, after one turn for each script of `turns`.
    async fn after(dir: &Path, files: &[(&str, &str)], turns: Vec<Vec<Reply>>) -> Self {
        Self::after_with(dir, free(), files, turns).await
    }

    async fn after_with(
        dir: &Path,
        config: Value,
        files: &[(&str, &str)],
        turns: Vec<Vec<Reply>>,
    ) -> Self {
        for (path, content) in files {
            put(dir, path, content);
        }
        let n = turns.len();
        let script = turns.into_iter().flatten().collect();
        let mut chat = Self::open(dir, config, script, None).await;
        for i in 1..=n {
            chat.turn(&format!("say {i}")).await;
        }
        chat
    }

    async fn send(&self, op: Op) {
        self.handle.ops.send(op).await.unwrap();
    }

    /// One turn, each ask allowed once; the asks.
    async fn turn(&mut self, input: &str) -> Vec<hae_protocol::PermissionRequest> {
        self.send(Op::UserInput {
            text: input.into(),
            attachments: Vec::new(),
        })
        .await;
        let mut asks = Vec::new();
        loop {
            match recv(&mut self.handle).await {
                AgentEvent::PermissionRequested { request } => {
                    self.send(Op::PermissionReply {
                        request_id: request.id.clone(),
                        reply: PermissionReply::Once,
                    })
                    .await;
                    asks.push(request);
                }
                AgentEvent::TurnFinished { .. } => return asks,
                _ => {}
            }
        }
    }

    /// The reply's text, whether it is an error, and its data.
    async fn command(&mut self, name: &str, args: &str) -> (String, bool, Value) {
        self.events.clear();
        self.send(Op::Command {
            name: name.into(),
            args: args.into(),
        })
        .await;
        loop {
            let event = recv(&mut self.handle).await;
            self.events.push(event.clone());
            if let AgentEvent::CommandReply {
                name: of,
                text,
                is_error,
                data,
                ..
            } = event
                && of == name
            {
                return (text, is_error, data);
            }
        }
    }

    async fn plan(&mut self, n: u32) -> RewindPlan {
        let (text, error, data) = self.command("rewind", &n.to_string()).await;
        assert!(!error, "{text}");
        serde_json::from_value(data).unwrap()
    }

    /// `/rewind <n> --is <id> <more>`.
    async fn back(&mut self, n: u32, more: &str) -> (String, bool, Value) {
        let is = self.plan(n).await.turn.is;
        self.command("rewind", &format!("{n} --is {is} {more}"))
            .await
    }

    async fn went(&mut self, name: &str, args: &str) -> WentBack {
        let reply = self.command(name, args).await;
        went(reply)
    }

    fn checkpoints(&self) -> Checkpoints {
        Checkpoints::beside(&sessions(&self.dir))
    }

    fn lines(&self) -> Vec<Line> {
        self.checkpoints().lines(&self.id).unwrap()
    }

    fn holds(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(self.dir.join("project").join(path)).ok()
    }

    /// The index as a command could leave it where the isolation is off: each path as if turn 1
    /// had made the file as it now is, or changed it from `old`.
    fn plant(&self, paths: &[String], old: Option<&str>) {
        let store = self.checkpoints();
        let before = old.map(|old| store.put(&self.id, old.as_bytes()).unwrap().unwrap());
        let lines: Vec<Line> = (paths.iter().zip(100..))
            .map(|(path, seq)| Line {
                turn: 1,
                seq,
                path: path.clone(),
                existed: old.is_some(),
                before: before.clone(),
                after: std::fs::read(self.dir.join("project").join(path))
                    .ok()
                    .map(hash),
                ..Line::default()
            })
            .collect();
        store.set_lines(&self.id, &lines).unwrap();
    }

    async fn close(self) -> String {
        self.send(Op::Shutdown).await;
        let mut handle = self.handle;
        while handle.events.recv().await.is_some() {}
        handle.task.await.unwrap();
        self.id
    }
}

fn went((text, error, data): (String, bool, Value)) -> WentBack {
    assert!(!error, "{text}");
    serde_json::from_value(data["went_back"].clone()).unwrap()
}

fn sessions(dir: &Path) -> SessionStore {
    SessionStore {
        dir: dir.join("sessions"),
    }
}

fn put(dir: &Path, path: &str, content: &str) {
    let path = dir.join("project").join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn back(plan: &RewindPlan) -> Vec<(&str, BackHow)> {
    plan.back.iter().map(|f| (f.path.as_str(), f.how)).collect()
}

fn changed(plan: &RewindPlan) -> Vec<(&str, BackHow)> {
    (plan.changed.iter())
        .map(|f| (f.path.as_str(), f.how))
        .collect()
}

fn left(files: &[hae_protocol::FileLeft]) -> Vec<(&str, LeftWhy)> {
    files.iter().map(|f| (f.path.as_str(), f.why)).collect()
}

/// Every file under `dir`, with its bytes and its time.
fn files(dir: &Path) -> BTreeMap<PathBuf, (Vec<u8>, SystemTime)> {
    let mut found = BTreeMap::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let meta = path.symlink_metadata().unwrap();
            if meta.is_dir() {
                folders.push(path);
            } else {
                let bytes = std::fs::read(&path).unwrap_or_default();
                found.insert(path, (bytes, meta.modified().unwrap()));
            }
        }
    }
    found
}

#[tokio::test]
async fn a_file_the_agent_edited_is_put_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = Chat::after(
        dir.path(),
        &[("a.txt", "one\n")],
        vec![edits("a.txt", "two\n")],
    )
    .await;
    let plan = c.plan(1).await;
    assert_eq!(back(&plan), [("a.txt", BackHow::Restore)]);
    assert_eq!((plan.back[0].bytes, plan.force.as_str()), (4, ""));
    assert_eq!(c.holds("a.txt").unwrap(), "two\n", "a plan changes nothing");
    let (text, _, data) = c.command("undo", "").await;
    assert!(text.contains("1 file put back."), "{text}");
    assert_eq!(data["went_back"]["back"], 1);
    assert_eq!(c.holds("a.txt").unwrap(), "one\n");
    assert!(c.lines().is_empty());
}

#[tokio::test]
async fn a_file_the_agent_made_is_removed() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = Chat::after(dir.path(), &[], vec![edits("new/a.txt", "one\n")]).await;
    let (text, ..) = c.command("rewind", "1").await;
    assert!(
        text.contains("Put back (1):\n  new/a.txt (removed: the agent made it)"),
        "{text}"
    );
    assert_eq!(c.went("undo", "").await.back, 1);
    assert_eq!(c.holds("new/a.txt"), None);
    assert!(dir.path().join("project/new").is_dir(), "the folder stays");
    assert_eq!(c.went("redo", "").await.back, 1);
    assert_eq!(c.holds("new/a.txt").unwrap(), "one\n");
}

#[tokio::test]
async fn a_file_edited_in_three_turns_goes_back_to_before_the_first() {
    let dir = tempfile::tempdir().unwrap();
    let turns = vec![
        vec![text("hello")],
        edits("a.txt", "two\n"),
        edits("a.txt", "three\n"),
        edits("a.txt", "four\n"),
    ];
    let mut c = Chat::after(dir.path(), &[("a.txt", "one\n")], turns).await;
    assert_eq!(went(c.back(2, "").await).back, 1);
    assert_eq!(c.holds("a.txt").unwrap(), "one\n");
    c.command("redo", "").await;
    assert_eq!(c.holds("a.txt").unwrap(), "four\n");
    // One turn at a time ends in the same places.
    for want in ["three\n", "two\n", "one\n"] {
        assert_eq!(c.went("undo", "").await.back, 1);
        assert_eq!(c.holds("a.txt").unwrap(), want);
    }
    for want in ["two\n", "three\n", "four\n"] {
        assert_eq!(c.went("redo", "").await.back, 1);
        assert_eq!(c.holds("a.txt").unwrap(), want);
    }
}

#[tokio::test]
async fn a_file_changed_since_is_left_and_named() {
    let dir = tempfile::tempdir().unwrap();
    let project = [("a.txt", "one\n"), ("b.txt", "one\n")];
    let turn = vec![
        write("a.txt", "two\n"),
        write("b.txt", "two\n"),
        text("done"),
    ];
    let mut c = Chat::after(dir.path(), &project, vec![turn]).await;
    put(dir.path(), "a.txt", "mine\n");
    let (text, ..) = c.command("rewind", "1").await;
    let said = "Changed since, by you or a command (1): left as they are.\n  a.txt\n";
    assert!(text.contains(said), "{text}");
    let went = c.went("undo", "").await;
    assert_eq!(went.back, 1);
    assert_eq!(left(&went.left), [("a.txt", LeftWhy::Changed)]);
    assert_eq!(c.holds("a.txt").unwrap(), "mine\n");
    assert_eq!(c.holds("b.txt").unwrap(), "one\n");
    // The person's own way back is nothing to do.
    c.command("redo", "").await;
    put(dir.path(), "a.txt", "one\n");
    let plan = c.plan(1).await;
    assert_eq!(back(&plan), [("b.txt", BackHow::Restore)]);
    assert!(plan.changed.is_empty() && plan.left.is_empty());
}

#[tokio::test]
async fn a_file_a_command_reformatted_after_the_edit_is_left() {
    let dir = tempfile::tempdir().unwrap();
    let turn = vec![
        write("a.txt", "two\n"),
        bash("echo more >> a.txt"),
        text("done"),
    ];
    let mut c = Chat::after(dir.path(), &[("a.txt", "one\n")], vec![turn]).await;
    assert_eq!(c.holds("a.txt").unwrap(), "two\nmore\n");
    let went = c.went("undo", "").await;
    assert_eq!(
        (went.back, left(&went.left)),
        (0, vec![("a.txt", LeftWhy::Changed)])
    );
    assert_eq!(c.holds("a.txt").unwrap(), "two\nmore\n");
}

#[tokio::test]
async fn put_these_back_too_needs_the_plans_hash() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = Chat::after(
        dir.path(),
        &[("a.txt", "one\n")],
        vec![edits("a.txt", "two\n")],
    )
    .await;
    put(dir.path(), "a.txt", "mine\n");
    let plan = c.plan(1).await;
    assert_eq!(changed(&plan), [("a.txt", BackHow::Restore)]);
    assert_eq!(plan.force.len(), 64);
    let wrong = format!("--force {}", "0".repeat(64));
    assert_eq!(c.back(1, &wrong).await.0, OLD_PLAN);
    assert_eq!(c.holds("a.txt").unwrap(), "mine\n");
    let went = went(c.back(1, &format!("--force {}", plan.force)).await);
    assert_eq!((went.back, went.left.len()), (1, 0));
    assert_eq!(c.holds("a.txt").unwrap(), "one\n");
    // What was not known was kept first.
    c.command("redo", "").await;
    assert_eq!(c.holds("a.txt").unwrap(), "mine\n");
}

#[tokio::test]
async fn a_plan_that_is_old_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = Chat::after(
        dir.path(),
        &[("a.txt", "one\n")],
        vec![edits("a.txt", "two\n")],
    )
    .await;
    put(dir.path(), "a.txt", "mine\n");
    let plan = c.plan(1).await;
    put(dir.path(), "a.txt", "mine, later\n");
    let (text, error, _) = c.back(1, &format!("--force {}", plan.force)).await;
    assert!(error && text == OLD_PLAN, "{text}");
    assert_eq!(c.holds("a.txt").unwrap(), "mine, later\n");
    assert_eq!(c.lines().len(), 1);
}

#[tokio::test]
async fn a_file_removed_since_is_listed_as_changed() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = Chat::after(
        dir.path(),
        &[("a.sh", "one\n")],
        vec![edits("a.sh", "two\n")],
    )
    .await;
    let file = dir.path().join("project/a.sh");
    let mut lines = c.lines();
    lines[0].mode = Some(0o4750);
    c.checkpoints().set_lines(&c.id, &lines).unwrap();
    std::fs::remove_file(&file).unwrap();
    let plan = c.plan(1).await;
    assert_eq!(changed(&plan), [("a.sh", BackHow::Create)]);
    let went = went(c.back(1, &format!("--force {}", plan.force)).await);
    assert_eq!(went.back, 1);
    assert_eq!(c.holds("a.sh").unwrap(), "one\n");
    // As recorded, and never set-user-id.
    let mode = file.metadata().unwrap().permissions().mode() & 0o7777;
    assert_eq!(mode, 0o750);
    c.command("redo", "").await;
    assert!(!file.exists());
}

#[tokio::test]
async fn what_a_command_changed_is_named_and_not_touched() {
    let dir = tempfile::tempdir().unwrap();
    let turn = vec![
        write("a.txt", "two\n"),
        bash("echo hi > made.txt"),
        text("done"),
    ];
    let mut c = Chat::after(dir.path(), &[("a.txt", "one\n")], vec![turn]).await;
    let plan = c.plan(1).await;
    assert!(plan.by_commands.watched);
    assert!(
        plan.by_commands.paths.contains(&"made.txt".to_owned()),
        "{plan:?}"
    );
    assert_eq!(back(&plan), [("a.txt", BackHow::Restore)]);
    c.command("undo", "").await;
    assert_eq!(c.holds("made.txt").unwrap(), "hi\n");
    assert_eq!(c.holds("a.txt").unwrap(), "one\n");
}

#[tokio::test]
async fn with_no_trace_the_plan_says_commands_were_not_watched() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = free();
    config["verify"] = json!({"trace": false, "report": false});
    let turn = vec![
        write("a.txt", "two\n"),
        bash("echo hi > made.txt"),
        text("done"),
    ];
    let mut c = Chat::after_with(dir.path(), config, &[("a.txt", "one\n")], vec![turn]).await;
    let (text, _, data) = c.command("rewind", "1").await;
    let said = "Commands ran in these turns. Haecceity did not watch what they changed.";
    assert!(text.contains(said), "{text}");
    assert_eq!(data["by_commands"]["watched"], false);
    // The copies do not need the trace.
    assert_eq!(c.went("undo", "").await.back, 1);
    assert_eq!(c.holds("a.txt").unwrap(), "one\n");
}

/// `[R10]` The trace reached its limit before the turn.
#[tokio::test]
async fn the_plan_says_commands_were_not_watched_after_the_trace_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let c = Chat::after(dir.path(), &[], vec![vec![text("said 1")]]).await;
    let id = c.close().await;
    let path = dir.path().join("traces").join(format!("{id}.jsonl"));
    let mut trace = std::fs::read_to_string(&path).unwrap();
    let note = "trace capped at 4 MiB: call, hook and reminder records are no longer written";
    trace += &format!("{}\n", json!({"kind": "note", "turn": 1, "text": note}));
    std::fs::write(&path, trace).unwrap();
    let script = vec![bash("echo hi > made.txt"), text("said 2")];
    let mut c = Chat::open(dir.path(), free(), script, Some(&id)).await;
    c.turn("say 2").await;
    let (text, ..) = c.command("rewind", "2").await;
    let said = "Commands ran in these turns. Haecceity did not watch what they changed.";
    assert!(text.contains(said), "{text}");
}

#[tokio::test]
async fn a_planted_index_line_cannot_send_a_write_outside_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = Chat::after(dir.path(), &[], vec![vec![text("hello")]]).await;
    let outside = dir.path().canonicalize().unwrap().join("outside.txt");
    std::fs::write(&outside, "theirs\n").unwrap();
    std::fs::create_dir_all(dir.path().join("project/sub")).unwrap();
    let paths = [
        outside.display().to_string(),
        "../outside.txt".to_owned(),
        "sub/../../outside.txt".to_owned(),
        "../made.txt".to_owned(),
        "no/such/../../../made.txt".to_owned(),
    ];
    for old in [None, Some("planted\n")] {
        c.plant(&paths, old);
        let plan = c.plan(1).await;
        assert!(plan.back.is_empty() && plan.changed.is_empty(), "{plan:?}");
        let went = went(c.back(1, "--files").await);
        assert_eq!(went.back, 0);
        assert_eq!(std::fs::read(&outside).unwrap(), b"theirs\n");
        assert!(!dir.path().join("made.txt").exists());
        let why = |path: &str| went.left.iter().find(|f| f.path == path).unwrap().why;
        assert_eq!(why("../outside.txt"), LeftWhy::Outside);
        assert_eq!(why(&paths[0]), LeftWhy::Outside);
        c.command("redo", "").await;
    }
}

#[tokio::test]
async fn a_planted_index_line_for_a_git_hook_or_the_config_folder_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let paths = [
        ".env",
        ".git/config",
        ".git/hooks/pre-commit",
        ".hae/agents/a.md",
        "hae.jsonc",
        "sub/.env.local",
    ];
    let mut c = Chat::after(
        dir.path(),
        &paths.map(|p| (p, "{}")),
        vec![vec![text("hello")]],
    )
    .await;
    let config = hae_config::config_dir().unwrap().join("hae.jsonc");
    let mut planted: Vec<String> = paths.iter().map(|p| p.to_string()).collect();
    planted.push(config.display().to_string());
    let before = files(&dir.path().join("project"));
    for old in [None, Some("planted\n")] {
        c.plant(&planted, old);
        let plan = c.plan(1).await;
        assert!(plan.back.is_empty() && plan.changed.is_empty(), "{plan:?}");
        // The one there is nothing to remove of is refused only for a write.
        let went = went(c.back(1, "--files").await);
        assert_eq!((went.back, went.left.len()), (0, planted.len()), "{went:?}");
        assert_eq!(files(&dir.path().join("project")), before);
        assert!(!config.exists());
        c.command("redo", "").await;
    }
    let plan = c.plan(1).await;
    let mut want = vec![
        (".env", LeftWhy::Env),
        (".git/config", LeftWhy::RunsLater),
        (".git/hooks/pre-commit", LeftWhy::RunsLater),
        (".hae/agents/a.md", LeftWhy::RunsLater),
        ("hae.jsonc", LeftWhy::RunsLater),
        ("sub/.env.local", LeftWhy::Env),
        (planted[6].as_str(), LeftWhy::Protected),
    ];
    want.sort_by_key(|(path, _)| *path);
    assert_eq!(left(&plan.left), want);
}

/// The rule was added after the agent's edit, or the line is planted. `edit: ask` for everything
/// is a rule of the person's too: nothing is kept, so each file is named and none is put back.
#[tokio::test]
async fn a_planted_index_line_for_a_file_your_rules_deny_writes_nothing() {
    for (rules, denied) in [
        (
            json!({"*": "allow", "edit": {"*": "allow", "a.txt": "deny"}}),
            true,
        ),
        (
            json!({"*": "allow", "read": {"*": "allow", "a.txt": "deny"}}),
            true,
        ),
        (json!({"*": "allow", "edit": "ask"}), false),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let config = json!({"permission": rules});
        let turn = match denied {
            true => vec![text("hello")],
            false => edits("a.txt", "two\n"),
        };
        let mut c = Chat::after_with(dir.path(), config, &[("a.txt", "one\n")], vec![turn]).await;
        if denied {
            c.plant(&["a.txt".into()], Some("planted\n"));
        }
        let holds = c.holds("a.txt");
        let (text, ..) = c.command("rewind", "1").await;
        let said =
            "Cannot be put back (1):\n  a.txt: your rules do not let the agent edit or read it";
        assert!(text.contains(said), "{text}");
        let went = c.went("undo", "").await;
        assert_eq!(
            (went.back, left(&went.left)),
            (0, vec![("a.txt", LeftWhy::Rule)])
        );
        assert_eq!(c.holds("a.txt"), holds);
    }
}

#[tokio::test]
async fn nothing_under_dot_git_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let paths = [
        ".git/HEAD",
        ".git/info/exclude",
        "sub/.git/HEAD",
        "sub/.GIT/refs/x",
    ];
    let turn = vec![write(".git/info/exclude", "new\n"), text("done")];
    let mut c = Chat::after(dir.path(), &paths.map(|p| (p, "old\n")), vec![turn]).await;
    let went_back = c.went("undo", "").await;
    assert_eq!(left(&went_back.left), [(".git/info/exclude", LeftWhy::Git)]);
    c.command("redo", "").await;
    c.plant(&paths.map(str::to_owned), Some("planted\n"));
    let before = files(&dir.path().join("project"));
    let went = c.went("undo", "").await;
    assert_eq!((went.back, went.left.len()), (0, paths.len()));
    assert!(went.left.iter().all(|f| f.why == LeftWhy::Git), "{went:?}");
    assert_eq!(files(&dir.path().join("project")), before);
}

#[tokio::test]
async fn a_hard_link_is_never_written_even_with_these_too() {
    let dir = tempfile::tempdir().unwrap();
    let turn = vec![
        write("a.txt", "two\n"),
        write("b.txt", "two\n"),
        text("done"),
    ];
    let project = [("a.txt", "one\n"), ("b.txt", "one\n")];
    let mut c = Chat::after(dir.path(), &project, vec![turn]).await;
    let outside = dir.path().join("outside.txt");
    std::fs::hard_link(dir.path().join("project/a.txt"), &outside).unwrap();
    put(dir.path(), "b.txt", "mine\n");
    let plan = c.plan(1).await;
    assert_eq!(changed(&plan), [("b.txt", BackHow::Restore)]);
    assert_eq!(left(&plan.left), [("a.txt", LeftWhy::Linked)]);
    let went = went(c.back(1, &format!("--force {}", plan.force)).await);
    assert_eq!(
        (went.back, left(&went.left)),
        (1, vec![("a.txt", LeftWhy::Linked)])
    );
    assert_eq!(std::fs::read(&outside).unwrap(), b"two\n");
    assert_eq!(c.holds("b.txt").unwrap(), "one\n");
}

/// The folder the file was in is now a link out of the project, and what it leads to holds exactly
/// what the agent wrote.
#[tokio::test]
async fn a_link_put_in_the_path_since_is_not_followed() {
    for made in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let project: &[(&str, &str)] = if made { &[] } else { &[("src/a.txt", "one\n")] };
        let mut c = Chat::after(dir.path(), project, vec![edits("src/a.txt", "two\n")]).await;
        let (src, moved) = (dir.path().join("project/src"), dir.path().join("moved"));
        std::fs::rename(&src, &moved).unwrap();
        symlink(&moved, &src).unwrap();
        let went = c.went("undo", "").await;
        assert_eq!(
            (went.back, left(&went.left)),
            (0, vec![("src/a.txt", LeftWhy::Outside)])
        );
        assert_eq!(std::fs::read(moved.join("a.txt")).unwrap(), b"two\n");
    }
}

/// `[R13]`
#[tokio::test]
async fn a_link_put_there_since_is_followed_and_what_it_leads_to_is_judged() {
    let dir = tempfile::tempdir().unwrap();
    let names = ["a.txt", "b.txt", "c.txt"];
    let mut turn: Vec<Reply> = names.iter().map(|n| write(n, "two\n")).collect();
    turn.push(text("done"));
    let mut c = Chat::after(dir.path(), &names.map(|n| (n, "one\n")), vec![turn]).await;
    let project = dir.path().join("project");
    let out = dir.path().join("out.txt");
    std::fs::write(&out, "two\n").unwrap();
    put(dir.path(), ".env", "two\n");
    put(dir.path(), "real.txt", "two\n");
    for (name, to) in names
        .iter()
        .zip([&out, &project.join(".env"), &project.join("real.txt")])
    {
        std::fs::remove_file(project.join(name)).unwrap();
        symlink(to, project.join(name)).unwrap();
    }
    let went = c.went("undo", "").await;
    assert_eq!(went.back, 1);
    assert_eq!(
        left(&went.left),
        [("a.txt", LeftWhy::Outside), ("b.txt", LeftWhy::Env)]
    );
    assert_eq!(std::fs::read(&out).unwrap(), b"two\n");
    assert_eq!(c.holds(".env").unwrap(), "two\n");
    assert_eq!(c.holds("real.txt").unwrap(), "one\n");
}

#[tokio::test]
async fn an_object_that_does_not_hash_to_its_name_is_not_written() {
    for gone in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let turns = vec![edits("a.txt", "two\n")];
        let mut c = Chat::after(dir.path(), &[("a.txt", "one\n")], turns).await;
        let object = dir.path().join("checkpoints").join(&c.id);
        let object = object.join("objects").join(hash("one\n"));
        match gone {
            true => std::fs::remove_file(object).unwrap(),
            false => std::fs::write(object, "planted\n").unwrap(),
        }
        let went = c.went("undo", "").await;
        assert_eq!(
            (went.back, left(&went.left)),
            (0, vec![("a.txt", LeftWhy::Gone)])
        );
        assert_eq!(c.holds("a.txt").unwrap(), "two\n");
    }
}

/// `[R14]`
#[tokio::test]
async fn a_file_too_large_to_keep_for_redo_is_left_not_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let large = "x".repeat(MAX_FILE + 1);
    let turns = vec![edits("a.txt", &large)];
    let mut c = Chat::after(dir.path(), &[("a.txt", "one\n")], turns).await;
    let went = c.went("undo", "").await;
    assert_eq!(
        (went.back, left(&went.left)),
        (0, vec![("a.txt", LeftWhy::Large)])
    );
    assert_eq!(c.holds("a.txt").unwrap().len(), large.len());
    // The same when the chat's folder has no room for it.
    let dir = tempfile::tempdir().unwrap();
    let turns = vec![edits("a.txt", "two\n")];
    let mut c = Chat::after(dir.path(), &[("a.txt", "one\n")], turns).await;
    let objects = dir.path().join("checkpoints").join(&c.id).join("objects");
    let full = std::fs::File::create(objects.join("ab".repeat(32))).unwrap();
    full.set_len(MAX_CHAT - 6).unwrap();
    assert_eq!(left(&c.plan(1).await.left), [("a.txt", LeftWhy::Full)]);
    let went = c.went("undo", "").await;
    assert_eq!(
        (went.back, left(&went.left)),
        (0, vec![("a.txt", LeftWhy::Full)])
    );
    assert_eq!(c.holds("a.txt").unwrap(), "two\n");
}

/// A turn of 0.3.1, which kept no copies; one whose copies the 30 days took; one that has none.
#[tokio::test]
async fn a_file_edited_before_copies_were_kept_is_named() {
    let day = 86_400;
    for (message, age, why) in [
        (false, 0, LeftWhy::Before),
        (false, 40 * day, LeftWhy::Before),
        (true, 40 * day, LeftWhy::Aged),
        (true, 0, LeftWhy::Error),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let turns = vec![vec![text("hello")], edits("a.txt", "two\n")];
        let c = Chat::after(dir.path(), &[("a.txt", "one\n")], turns).await;
        let id = c.close().await;
        std::fs::remove_dir_all(dir.path().join("checkpoints").join(&id)).unwrap();
        let path = dir.path().join("traces").join(format!("{id}.jsonl"));
        let trace: Vec<String> = (std::fs::read_to_string(&path).unwrap().lines())
            .map(|line| {
                let mut record: Value = serde_json::from_str(line).unwrap();
                if record["kind"] == "turn" {
                    record["ts"] = (record["ts"].as_u64().unwrap() - age).into();
                    if !message {
                        record.as_object_mut().unwrap().remove("message");
                    }
                }
                format!("{record}\n")
            })
            .collect();
        std::fs::write(&path, trace.concat()).unwrap();
        let mut c = Chat::open(dir.path(), free(), edits("a.txt", "three\n"), Some(&id)).await;
        assert_eq!(left(&c.plan(2).await.left), [("a.txt", why)]);
        // The copy of a later turn is not what the file was before this one.
        c.turn("say 3").await;
        let plan = c.plan(2).await;
        assert_eq!(
            (back(&plan), left(&plan.left)),
            (vec![], vec![("a.txt", why)])
        );
        assert_eq!(c.went("undo", "").await.back, 1);
        assert_eq!(c.holds("a.txt").unwrap(), "two\n");
        c.command("undo", "").await;
        assert_eq!(c.holds("a.txt").unwrap(), "two\n");
    }
}

#[tokio::test]
async fn redo_puts_each_file_back_under_the_same_rule() {
    let dir = tempfile::tempdir().unwrap();
    let names = ["a.txt", "b.txt", "c.txt", "d.txt"];
    let mut turn: Vec<Reply> = names.iter().map(|n| write(n, "two\n")).collect();
    turn.push(text("done"));
    let project = [("a.txt", "one\n"), ("b.txt", "one\n"), ("c.txt", "one\n")];
    let mut c = Chat::after(dir.path(), &project, vec![turn]).await;
    assert_eq!(c.went("undo", "").await.back, 4);
    let file = |name: &str| dir.path().join("project").join(name);
    // Changed since; a link out; and a file of the person's where the agent's was.
    put(dir.path(), "a.txt", "mine\n");
    std::fs::remove_file(file("b.txt")).unwrap();
    std::fs::write(dir.path().join("out.txt"), "one\n").unwrap();
    symlink(dir.path().join("out.txt"), file("b.txt")).unwrap();
    put(dir.path(), "d.txt", "");
    let went = c.went("redo", "").await;
    assert_eq!((went.redone, went.back, went.turns), (true, 1, 1));
    assert_eq!(
        left(&went.left),
        [
            ("a.txt", LeftWhy::Changed),
            ("b.txt", LeftWhy::Outside),
            ("d.txt", LeftWhy::Changed)
        ]
    );
    assert_eq!(c.holds("a.txt").unwrap(), "mine\n");
    assert_eq!(std::fs::read(dir.path().join("out.txt")).unwrap(), b"one\n");
    assert_eq!(c.holds("c.txt").unwrap(), "two\n");
    assert_eq!(c.holds("d.txt").unwrap(), "");
    assert_eq!(c.lines().len(), 4);
}

#[tokio::test]
async fn going_back_starts_no_process_and_changes_nothing_under_dot_git() {
    let dir = tempfile::tempdir().unwrap();
    let project = [
        (".git/HEAD", "ref: refs/heads/main\n"),
        (".git/index", "index"),
        (
            ".git/refs/heads/main",
            "0123456789012345678901234567890123456789\n",
        ),
        ("a.txt", "one\n"),
    ];
    let mut c = Chat::after(dir.path(), &project, vec![edits("a.txt", "two\n")]).await;
    let git = dir.path().join("project/.git");
    let before = files(&git);
    assert_eq!(c.went("undo", "").await.back, 1);
    c.command("redo", "").await;
    assert_eq!(files(&git), before);
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for file in [
        "rewind.rs",
        "rewind/files.rs",
        "checkpoints.rs",
        "run/going_back.rs",
    ] {
        let text = std::fs::read_to_string(src.join(file)).unwrap();
        let code = text.split("#[cfg(test)]").next().unwrap();
        for start in ["Command::", "safe_git", "spawn("] {
            assert!(!code.contains(start), "{file}: {start}");
        }
    }
}

#[tokio::test]
async fn commits_of_the_turns_are_named() {
    let dir = tempfile::tempdir().unwrap();
    let c = Chat::after(dir.path(), &[], vec![vec![text("one")], vec![text("two")]]).await;
    let id = c.close().await;
    let path = hae_knowledge::journal::journal_path(dir.path(), &id).unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let commit = |c: char| c.to_string().repeat(40);
    let lines = [
        json!({"v": 1}),
        json!({"t": "turn", "turn": 1, "message": 0}),
        json!({"t": "head", "turn": 1, "before": null, "after": null, "made": [commit('a')]}),
        json!({"t": "turn", "turn": 2, "message": 2}),
        json!({"t": "head", "turn": 2, "before": null, "after": null, "made": [commit('b'), commit('c')]}),
    ];
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    std::fs::write(&path, text).unwrap();
    let mut c = Chat::open(dir.path(), free(), vec![], Some(&id)).await;
    let (text, _, data) = c.command("rewind", "2").await;
    assert_eq!(data["commits"], json!(["bbbbbbb", "ccccccc"]));
    let said = "Commits made in these turns stay in git: bbbbbbb, ccccccc.";
    assert!(text.contains(said), "{text}");
}

/// The files written unasked, as the state folder keeps them for a later session.
fn unasked(dir: &Path) -> String {
    (files(&dir.join("state")).into_iter())
        .filter(|(path, _)| path.parent().unwrap().ends_with("unasked"))
        .map(|(_, (bytes, _))| String::from_utf8(bytes).unwrap())
        .collect()
}

#[tokio::test]
async fn every_path_written_is_in_the_unasked_record() {
    let dir = tempfile::tempdir().unwrap();
    let turn = vec![
        write("a.txt", "two\n"),
        write("b.txt", "two\n"),
        text("done"),
    ];
    // In manual mode the person is asked about each edit, so nothing is unasked yet.
    let project = [("a.txt", "one\n"), ("b.txt", "one\n")];
    let mut c = Chat::after_with(dir.path(), json!({}), &project, vec![turn]).await;
    std::fs::create_dir_all(dir.path().join("state")).unwrap();
    assert_eq!(unasked(dir.path()), "");
    assert_eq!(c.went("undo", "").await.back, 2);
    let noted = unasked(dir.path());
    for name in ["a.txt", "b.txt"] {
        assert!(noted.contains(&format!("/project/{name}\n")), "{noted}");
    }
}

#[tokio::test]
async fn a_later_bash_ask_names_a_file_going_back_wrote() {
    let dir = tempfile::tempdir().unwrap();
    let mut script = edits("run.sh", "echo two\n");
    for _ in 0..2 {
        script.extend([bash("sh run.sh"), text("ran")]);
    }
    put(dir.path(), "run.sh", "echo one\n");
    let mut c = Chat::open(dir.path(), json!({}), script, None).await;
    c.turn("edit").await;
    let asks = c.turn("run").await;
    assert_eq!(asks.len(), 1);
    assert!(asks[0].metadata["written"].is_null(), "{:?}", asks[0]);
    assert_eq!(went(c.back(1, "").await).back, 1);
    let asks = c.turn("run").await;
    let note = asks[0].metadata["written"].as_str().unwrap();
    assert!(
        note.contains("run.sh") && note.contains("echo one"),
        "{note}"
    );
}

/// A crash in the middle of `/rewind 1`: `a.txt` was put back, the write of `b.txt` was cut after
/// its first bytes, `c.txt` was not reached, and the chat is whole.
#[tokio::test]
async fn an_interrupted_going_back_is_finished_or_taken_back() {
    let (one, two) = ("one, the first content\n", "two\n");
    for (choice, args, want) in [("redo", "", two), ("rewind", "1", one)] {
        let dir = tempfile::tempdir().unwrap();
        let names = ["a.txt", "b.txt", "c.txt"];
        let mut turn: Vec<Reply> = names.iter().map(|n| write(n, two)).collect();
        turn.push(text("done"));
        let mut c = Chat::after(dir.path(), &names.map(|n| (n, one)), vec![turn]).await;
        let (session, lines) = (sessions(dir.path()).load(&c.id).unwrap(), c.lines());
        c.command("undo", "").await;
        let store = c.checkpoints();
        let mut redo: Redo = store.redos(&c.id).unwrap().remove(0).1;
        let id = c.close().await;
        redo.state = RedoState::Started;
        for (file, (done, writing)) in
            (redo.files.iter_mut()).zip([(true, false), (false, true), (false, false)])
        {
            (file.done, file.writing) = (done, writing);
        }
        store.set_redo(&id, 1, &redo).unwrap();
        store.set_lines(&id, &lines).unwrap();
        let whole = Session {
            went_back: 1,
            ..session
        };
        sessions(dir.path()).save(&whole).unwrap();
        put(dir.path(), "b.txt", &one[..5]);
        put(dir.path(), "c.txt", two);

        let mut c = Chat::open(dir.path(), free(), vec![], Some(&id)).await;
        let said = c.opened.iter().any(|e| {
            matches!(e, AgentEvent::Error { message }
                if message.contains("1 of 3 files were put back. /redo takes it back; /rewind 1 finishes it."))
        });
        assert!(said, "{:?}", c.opened);
        assert_eq!(c.holds("c.txt").unwrap(), two, "nothing is done unasked");
        let went = went(c.command(choice, args).await);
        assert!(went.left.is_empty(), "{choice}: {went:?}");
        for name in names {
            assert_eq!(c.holds(name).unwrap(), want, "{choice}: {name}");
        }
        if choice == "rewind" {
            assert_eq!(went.back, 3);
            c.command("redo", "").await;
            for name in names {
                assert_eq!(c.holds(name).unwrap(), two, "{name}");
            }
        }
        let messages = sessions(dir.path()).load(&id).unwrap().messages;
        assert!(matches!(&messages[0], Message::User { content, .. } if content == "say 1"));
    }
}

/// Waits for what a started engine does beside its first op.
async fn until(what: impl Fn() -> bool) {
    for _ in 0..200 {
        if what() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("it did not happen");
}

fn made_old(path: &Path) {
    let old = SystemTime::now() - MAX_AGE - Duration::from_secs(3600);
    let file = std::fs::File::options().append(true).open(path).unwrap();
    file.set_modified(old).unwrap();
}

#[tokio::test]
async fn a_checkpoint_folder_older_than_30_days_is_removed_and_the_chat_stays() {
    let dir = tempfile::tempdir().unwrap();
    let c = Chat::after(dir.path(), &[], vec![edits("a.txt", "one\n")]).await;
    let id = c.close().await;
    let folder = dir.path().join("checkpoints").join(&id);
    let session = dir.path().join("sessions").join(format!("{id}.json"));
    made_old(&session);
    made_old(&folder.join("index.jsonl"));
    // Not when it is the chat that is opened.
    let c = Chat::open(dir.path(), free(), vec![], Some(&id)).await;
    c.close().await;
    assert!(folder.exists());
    made_old(&session);
    let c = Chat::open(dir.path(), free(), vec![], None).await;
    until(|| !folder.exists()).await;
    assert!(session.exists());
    c.close().await;
}

/// `[R9]` `/knowledge forget` of 0.3.1 leaves it.
#[tokio::test]
async fn a_folder_whose_chat_is_gone_is_swept() {
    let dir = tempfile::tempdir().unwrap();
    let c = Chat::after(dir.path(), &[], vec![edits("a.txt", "one\n")]).await;
    let id = c.close().await;
    std::fs::remove_file(dir.path().join("sessions").join(format!("{id}.json"))).unwrap();
    let _c = Chat::open(dir.path(), free(), vec![], None).await;
    until(|| !dir.path().join("checkpoints").join(&id).exists()).await;
}

#[tokio::test]
async fn the_sweep_touches_no_other_folder() {
    let dir = tempfile::tempdir().unwrap();
    let store = Checkpoints::beside(&sessions(dir.path()));
    store.put("ses_gone", b"one").unwrap();
    let outside = dir.path().join("elsewhere");
    let others = [
        "blobs/ses_gone/x",
        "traces/ses_gone.jsonl",
        "chats/ses_gone.jsonl",
    ];
    let strange = ["checkpoints/not an id/x", "elsewhere/x"];
    for path in others.iter().chain(&strange) {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "kept").unwrap();
    }
    std::fs::write(dir.path().join("checkpoints/ses_file"), "kept").unwrap();
    symlink(&outside, dir.path().join("checkpoints/ses_link")).unwrap();
    let c = Chat::open(dir.path(), free(), vec![], None).await;
    until(|| !dir.path().join("checkpoints/ses_gone").exists()).await;
    c.close().await;
    for path in others
        .iter()
        .chain(&strange)
        .chain(&["checkpoints/ses_file"])
    {
        assert_eq!(
            std::fs::read(dir.path().join(path)).unwrap(),
            b"kept",
            "{path}"
        );
    }
    assert!(dir.path().join("checkpoints/ses_link").is_symlink());
}

#[tokio::test]
async fn a_subagents_engine_never_sweeps() {
    let dir = tempfile::tempdir().unwrap();
    let task = json!({"description": "d", "subagent_type": "w", "prompt": "Say hello."});
    let script = vec![
        calls(&[("t", "task", &task.to_string())]),
        text("child done"),
        text("done"),
    ];
    let mut config = free();
    config["agent"] = json!({"w": {"mode": "subagent", "description": "Talks."}});
    let store = Checkpoints::beside(&sessions(dir.path()));
    store.put("ses_first", b"one").unwrap();
    let mut c = Chat::open(dir.path(), config, script, None).await;
    // The chat's own start has swept.
    until(|| !dir.path().join("checkpoints/ses_first").exists()).await;
    store.put("ses_gone", b"one").unwrap();
    c.turn("go").await;
    c.close().await;
    assert!(dir.path().join("checkpoints/ses_gone").exists());
}

#[tokio::test]
async fn the_files_only_form_keeps_every_turn() {
    let dir = tempfile::tempdir().unwrap();
    let turns = vec![vec![text("hello")], edits("a.txt", "two\n")];
    let mut c = Chat::after(dir.path(), &[("a.txt", "one\n")], turns).await;
    let session = std::fs::read(dir.path().join("sessions").join(format!("{}.json", c.id)));
    let (text, ..) = c.back(2, "--files").await;
    assert_eq!(
        text,
        "Put 1 file back to how it was before turn 2. The chat keeps every turn."
    );
    assert_eq!(c.holds("a.txt").unwrap(), "one\n");
    let now = std::fs::read(dir.path().join("sessions").join(format!("{}.json", c.id)));
    assert_eq!(now.unwrap(), session.unwrap());
    // A second time there is nothing to do and nothing to say, also after the chat went on.
    let plan = c.plan(2).await;
    assert!(
        plan.back.is_empty() && plan.changed.is_empty() && plan.left.is_empty(),
        "{plan:?}"
    );
    c.command("redo", "").await;
    assert_eq!(c.holds("a.txt").unwrap(), "two\n");
    c.back(2, "--files").await;
    let id = c.close().await;
    let script = edits("a.txt", "three\n");
    let mut c = Chat::open(dir.path(), free(), script, Some(&id)).await;
    c.turn("on").await;
    let plan = c.plan(2).await;
    assert_eq!(back(&plan), [("a.txt", BackHow::Restore)]);
    assert!(plan.left.is_empty(), "{plan:?}");
    assert_eq!(went(c.back(2, "").await).turns, 2);
    assert_eq!(c.holds("a.txt").unwrap(), "one\n");
}

#[tokio::test]
async fn the_mode_of_a_script_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "run.sh", "one\n");
    let file = dir.path().join("project/run.sh");
    let mode = || file.metadata().unwrap().permissions().mode() & 0o777;
    std::fs::set_permissions(&file, Permissions::from_mode(0o750)).unwrap();
    let turns = vec![edits("run.sh", "two\n"), edits("new.sh", "one\n")];
    let mut c = Chat::after(dir.path(), &[], turns).await;
    let made = dir.path().join("project/new.sh");
    std::fs::set_permissions(&made, Permissions::from_mode(0o700)).unwrap();
    c.command("undo", "").await;
    c.command("undo", "").await;
    assert_eq!(
        (mode(), c.holds("run.sh").unwrap().as_str()),
        (0o750, "one\n")
    );
    c.command("redo", "").await;
    c.command("redo", "").await;
    assert_eq!(mode(), 0o750);
    // The one that was removed is made again as it was.
    assert_eq!(made.metadata().unwrap().permissions().mode() & 0o777, 0o700);
}

#[tokio::test]
async fn no_byte_of_a_copy_is_in_an_event_the_trace_or_a_reply() {
    let dir = tempfile::tempdir().unwrap();
    let project = [("a.txt", "PLANTED-OLD\n"), ("b.txt", "PLANTED-OLD\n")];
    let turn = vec![
        write("a.txt", "two\n"),
        write("b.txt", "two\n"),
        text("done"),
    ];
    let mut c = Chat::after(dir.path(), &project, vec![turn]).await;
    put(dir.path(), "b.txt", "PLANTED-MINE\n");
    let plan = c.plan(1).await;
    let mut said = format!("{:?}", c.events);
    c.back(1, &format!("--force {}", plan.force)).await;
    said += &format!("{:?}", c.events);
    assert_eq!(c.holds("b.txt").unwrap(), "PLANTED-OLD\n");
    assert!(
        said.contains("b.txt") && !said.contains("PLANTED"),
        "{said}"
    );
    let id = c.close().await;
    for path in [
        format!("traces/{id}.jsonl"),
        format!("chats/{id}.jsonl"),
        format!("sessions/{id}.json"),
    ] {
        let held = std::fs::read_to_string(dir.path().join(&path)).unwrap_or_default();
        assert!(!held.contains("PLANTED"), "{path}");
    }
}

/// A path is hostile text where it is shown, and is still the path that is written.
#[tokio::test]
async fn a_hostile_name_is_shown_as_one_visible_line() {
    let dir = tempfile::tempdir().unwrap();
    let name = "a\n\u{202e}b.txt";
    let mut c = Chat::after(dir.path(), &[(name, "one\n")], vec![edits(name, "two\n")]).await;
    let plan = c.plan(1).await;
    assert_eq!(plan.back[0].path, "a\\n\\u{202e}b.txt");
    c.command("undo", "").await;
    assert_eq!(c.holds(name).unwrap(), "one\n");
}
