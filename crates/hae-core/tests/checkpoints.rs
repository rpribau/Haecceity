//! RW1 (docs/design/REWIND.md D6, §5): what the engine keeps of a file before `write` or `edit`
//! replaces it, what it never keeps, and the folder it keeps it in. Every folder is temporary.
#![cfg(unix)]

mod common;

use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use common::*;
use hae_core::checkpoints::{
    Checkpoints, Found, Line, MAX_AGE, MAX_CHAT, MAX_FILE, Redo, RedoFile, RedoState,
};
use hae_core::{EngineDeps, Session, SessionStore};
use hae_protocol::{
    AgentEvent, LeftWhy, Message, Op, PermissionMode, PermissionReply, RewindWhat, TrustDecision,
    TrustKind,
};
use hae_tools::ToolRegistry;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

fn hash(bytes: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// An engine in manual mode over the built-in tools; `files` are in its project.
async fn start(files: &[(&str, &str)], config: Value, script: Vec<Reply>) -> Harness {
    start_as(files, config, script, true).await
}

async fn start_as(
    files: &[(&str, &str)],
    config: Value,
    script: Vec<Reply>,
    person: bool,
) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    for (path, text) in files {
        let path = dir.path().join("project").join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let provider = ScriptedProvider::new(script);
    let mut deps = deps(
        dir.path(),
        provider.clone(),
        ToolRegistry::with_builtins(),
        config,
    );
    deps.trust_screen = person;
    deps.config_write = person;
    // `hae run` starts in auto.
    let mode = if person {
        PermissionMode::Manual
    } else {
        PermissionMode::Auto
    };
    from(deps, provider, dir, mode).await
}

async fn from(
    deps: EngineDeps,
    provider: Arc<ScriptedProvider>,
    dir: tempfile::TempDir,
    mode: PermissionMode,
) -> Harness {
    let mut handle = hae_core::spawn_with_mode(deps, mode, false);
    let AgentEvent::SessionStarted { session_id, .. } = recv(&mut handle).await else {
        panic!("no session");
    };
    Harness {
        handle,
        provider,
        dir,
        session_id,
    }
}

fn write(id: &str, path: impl AsRef<Path>, content: &str) -> (String, String, String) {
    let args = json!({"filePath": path.as_ref(), "content": content});
    (id.into(), "write".into(), args.to_string())
}

fn step(list: &[(String, String, String)]) -> Reply {
    let refs: Vec<_> = (list.iter())
        .map(|(a, b, c)| (a.as_str(), b.as_str(), c.as_str()))
        .collect();
    calls(&refs)
}

/// Allows once whatever asks, a subagent's asks too.
fn allow(event: &AgentEvent) -> Vec<Op> {
    match event {
        AgentEvent::Subagent { event, .. } => allow(event),
        AgentEvent::PermissionRequested { request } => vec![Op::PermissionReply {
            request_id: request.id.clone(),
            reply: PermissionReply::Once,
        }],
        _ => Vec::new(),
    }
}

fn checkpoints(h: &Harness) -> Checkpoints {
    Checkpoints::beside(&h.store())
}

fn lines(h: &Harness) -> Vec<Line> {
    checkpoints(h).lines(&h.session_id).unwrap()
}

/// `(path, left)` of each line.
fn left(h: &Harness) -> Vec<(String, Option<LeftWhy>)> {
    lines(h).into_iter().map(|l| (l.path, l.left)).collect()
}

fn objects(h: &Harness) -> Vec<String> {
    let dir = h.dir.path().join("checkpoints").join(&h.session_id);
    (std::fs::read_dir(dir.join("objects")).into_iter())
        .flatten()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect()
}

/// What the engine said about copies.
fn said(events: &[AgentEvent]) -> Vec<&str> {
    (events.iter())
        .filter_map(|e| match e {
            AgentEvent::Error { message } => Some(message.as_str()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn the_first_write_of_a_turn_keeps_the_files_earlier_content() {
    let mut h = start(
        &[("src/a.rs", "one\n")],
        json!({}),
        vec![
            step(&[write("w", "src/a.rs", "two\n")]),
            text("done"),
            calls(&[(
                "e",
                "edit",
                r#"{"filePath": "src/a.rs", "oldString": "two", "newString": "three"}"#,
            )]),
            text("done"),
        ],
    )
    .await;
    let file = h.project().join("src/a.rs");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640)).unwrap();
    h.turn_with("go", allow).await;
    let first = Line {
        turn: 1,
        message: 0,
        seq: 0,
        path: "src/a.rs".into(),
        existed: true,
        mode: Some(0o640),
        before: Some(hash("one\n")),
        after: Some(hash("two\n")),
        bytes: Some(4),
        left: None,
        child: None,
    };
    assert_eq!(lines(&h), std::slice::from_ref(&first));
    let store = checkpoints(&h);
    assert_eq!(
        store.object(&h.session_id, &hash("one\n")).unwrap(),
        b"one\n"
    );
    // The next turn keeps its own.
    h.turn_with("again", allow).await;
    let kept = lines(&h);
    assert_eq!(kept.len(), 2);
    assert_eq!(kept[0], first);
    assert_eq!(kept[1].turn, 2);
    assert_eq!(kept[1].message, 4, "the index of its first message");
    assert_eq!(kept[1].before, Some(hash("two\n")));
    assert_eq!(kept[1].after, Some(hash("three\n")));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "three\n");
    let dir = h.dir.path().join("checkpoints");
    let mode = |p: &Path| p.metadata().unwrap().permissions().mode() & 0o777;
    let chat = dir.join(&h.session_id);
    for (path, want) in [
        (dir, 0o700),
        (chat.clone(), 0o700),
        (chat.join("objects"), 0o700),
        (chat.join("objects").join(hash("one\n")), 0o600),
        (chat.join("index.jsonl"), 0o600),
    ] {
        assert_eq!(mode(&path), want, "{}", path.display());
    }
}

#[tokio::test]
async fn a_second_write_in_the_turn_keeps_nothing_more_and_moves_the_after_hash() {
    let mut h = start(
        &[("a.txt", "one\n")],
        json!({}),
        vec![
            step(&[write("w1", "a.txt", "two\n")]),
            step(&[write("w2", "a.txt", "three\n")]),
            text("done"),
        ],
    )
    .await;
    h.turn_with("go", allow).await;
    let kept = lines(&h);
    assert_eq!(kept.len(), 2);
    assert_eq!(kept[0].after, Some(hash("two\n")));
    for line in &kept {
        assert_eq!(line.before, Some(hash("one\n")));
    }
    assert_eq!(kept[1].after, Some(hash("three\n")));
    assert_eq!(objects(&h), [hash("one\n")]);
}

#[tokio::test]
async fn a_new_file_is_recorded_as_not_there_before() {
    let mut h = start(
        &[],
        json!({}),
        vec![step(&[write("w", "new/a.txt", "one\n")]), text("done")],
    )
    .await;
    h.turn_with("go", allow).await;
    let kept = lines(&h);
    assert_eq!(kept.len(), 1);
    assert!(!kept[0].existed && kept[0].before.is_none() && kept[0].left.is_none());
    assert_eq!(kept[0].path, "new/a.txt");
    assert_eq!(kept[0].after, Some(hash("one\n")));
    assert!(objects(&h).is_empty());
}

#[tokio::test]
async fn an_env_file_a_git_hook_a_config_file_and_a_bound_file_are_never_kept() {
    let paths = [
        ".env",
        ".git/hooks/pre-commit",
        "hae.jsonc",
        "hook.sh",
        "plain.txt",
    ];
    let writes: Vec<_> = paths.iter().map(|p| write(p, p, "new\n")).collect();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir_all(project.join(".git/hooks")).unwrap();
    std::fs::create_dir_all(dir.path().join("global")).unwrap();
    for path in paths {
        std::fs::write(project.join(path), "old\n").unwrap();
    }
    let hook = json!({"hooks": {"h": {"event": "turn_end", "command": "sh hook.sh"}}});
    std::fs::write(project.join("hae.jsonc"), hook.to_string()).unwrap();
    let provider = ScriptedProvider::new(vec![step(&writes), text("done")]);
    let mut deps = deps(
        dir.path(),
        provider.clone(),
        ToolRegistry::with_builtins(),
        json!({}),
    );
    deps.config = hae_config::load(&hae_config::LoadOptions {
        cwd: project,
        global_dir: Some(dir.path().join("global")),
        env: Default::default(),
        cli_overrides: None,
    })
    .unwrap();
    let mut h = from(deps, provider, dir, PermissionMode::Manual).await;
    let events = settle_trust(&mut h, Some(TrustDecision::Session)).await;
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AgentEvent::TrustPending { item, .. }
            if item.kind() == TrustKind::Hook)),
        "{events:?}"
    );
    h.turn_with("go", allow).await;
    let mut found = left(&h);
    found.sort_by_key(|(path, _)| path.clone());
    let want = [
        Some(LeftWhy::Env),
        Some(LeftWhy::RunsLater),
        Some(LeftWhy::RunsLater),
        Some(LeftWhy::Bound),
        None,
    ];
    let want: Vec<_> = paths.iter().map(|p| p.to_string()).zip(want).collect();
    assert_eq!(found, want);
    assert_eq!(objects(&h), [hash("old\n")], "the plain file's");
}

#[tokio::test]
async fn a_file_outside_the_project_is_never_kept() {
    let outside = tempfile::tempdir().unwrap();
    let outside = outside.path().canonicalize().unwrap().join("a.txt");
    std::fs::create_dir_all(outside.parent().unwrap()).unwrap();
    std::fs::write(&outside, "old\n").unwrap();
    let mut h = start(
        &[],
        json!({}),
        vec![
            step(&[write("w", &outside, "new\n"), write("l", "link", "newer\n")]),
            text("done"),
        ],
    )
    .await;
    // A name in the project that leads outside is outside.
    symlink(&outside, h.project().join("link")).unwrap();
    h.turn_with("go", allow).await;
    let path = outside.display().to_string();
    let why = Some(LeftWhy::Outside);
    assert_eq!(left(&h), [(path.clone(), why), (path, why)]);
    assert!(objects(&h).is_empty());
}

#[tokio::test]
async fn nothing_of_a_file_that_is_not_kept_is_stored_not_even_a_hash() {
    let mut h = start(
        &[(".env", "TOKEN=old-planted\n")],
        json!({}),
        vec![
            step(&[write("w", ".env", "TOKEN=new-planted\n")]),
            text("done"),
        ],
    )
    .await;
    h.turn_with("go", allow).await;
    assert_eq!(left(&h), [(".env".to_owned(), Some(LeftWhy::Env))]);
    let chat = h.dir.path().join("checkpoints").join(&h.session_id);
    let names: Vec<_> = (std::fs::read_dir(&chat).unwrap())
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, ["index.jsonl"]);
    let index = std::fs::read_to_string(chat.join("index.jsonl")).unwrap();
    for planted in [
        "planted",
        &hash("TOKEN=old-planted\n"),
        &hash("TOKEN=new-planted\n"),
        "before",
        "after",
        "bytes",
        "mode",
    ] {
        assert!(!index.contains(planted), "{planted}: {index}");
    }
}

#[tokio::test]
async fn a_file_over_4_mib_is_not_kept() {
    let large = "x".repeat(MAX_FILE + 1);
    let most = "y".repeat(MAX_FILE);
    let mut h = start(
        &[("large.txt", &large), ("most.txt", &most)],
        json!({}),
        vec![
            step(&[write("a", "large.txt", "a\n")]),
            step(&[write("b", "most.txt", "b\n")]),
            text("done"),
        ],
    )
    .await;
    h.turn_with("go", allow).await;
    assert_eq!(
        left(&h),
        [
            ("large.txt".to_owned(), Some(LeftWhy::Large)),
            ("most.txt".to_owned(), None)
        ]
    );
    assert_eq!(objects(&h), [hash(&most)]);
}

#[tokio::test]
async fn a_full_folder_keeps_nothing_more_and_says_so_once() {
    let mut h = start(
        &[("a.txt", "a\n"), ("b.txt", "b\n"), ("c.txt", "c\n")],
        json!({}),
        vec![
            step(&[write("a", "a.txt", "1\n")]),
            step(&[write("b", "b.txt", "2\n")]),
            text("done"),
            step(&[write("c", "c.txt", "3\n")]),
            text("done"),
        ],
    )
    .await;
    // A file with no blocks stands for a full folder.
    let chat = h.dir.path().join("checkpoints").join(&h.session_id);
    std::fs::create_dir_all(chat.join("objects")).unwrap();
    let object = std::fs::File::create(chat.join("objects").join("ab".repeat(32))).unwrap();
    object.set_len(MAX_CHAT).unwrap();
    let mut events = h.turn_with("go", allow).await;
    events.extend(h.turn_with("again", allow).await);
    let full = Some(LeftWhy::Full);
    assert_eq!(
        left(&h),
        ["a.txt", "b.txt", "c.txt"].map(|p| (p.to_owned(), full))
    );
    assert_eq!(objects(&h).len(), 1);
    assert_eq!(
        said(&events),
        [
            "This chat's checkpoints are full (256 MiB). Files the agent changes from now on are \
             not kept for going back."
        ]
    );
    assert_eq!(
        std::fs::read_to_string(h.project().join("c.txt")).unwrap(),
        "3\n"
    );
}

#[tokio::test]
async fn a_copy_that_cannot_be_written_does_not_fail_the_edit() {
    let mut h = start(
        &[("a.txt", "a\n"), ("b.txt", "b\n")],
        json!({}),
        vec![
            step(&[write("a", "a.txt", "1\n")]),
            step(&[write("b", "b.txt", "2\n")]),
            text("done"),
        ],
    )
    .await;
    // The folder cannot be made: a file has its name.
    std::fs::write(h.dir.path().join("checkpoints"), "in the way").unwrap();
    let events = h.turn_with("go", allow).await;
    for (path, now) in [("a.txt", "1\n"), ("b.txt", "2\n")] {
        assert_eq!(
            std::fs::read_to_string(h.project().join(path)).unwrap(),
            now
        );
    }
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, AgentEvent::ToolCallFinished { is_error: true, .. }))
    );
    let said = said(&events);
    assert_eq!(said.len(), 1, "once a chat: {said:?}");
    assert!(
        said[0].starts_with("A file's earlier content could not be kept ("),
        "{said:?}"
    );
}

#[tokio::test]
async fn the_same_content_twice_is_one_object() {
    let mut h = start(
        &[("a.txt", "same\n"), ("b.txt", "same\n")],
        json!({}),
        vec![
            step(&[write("a", "a.txt", "1\n"), write("b", "b.txt", "2\n")]),
            text("done"),
        ],
    )
    .await;
    h.turn_with("go", allow).await;
    let kept = lines(&h);
    assert_eq!(kept.len(), 2);
    for line in &kept {
        assert_eq!(line.before, Some(hash("same\n")));
        assert!(line.after.is_some());
    }
    assert_ne!(kept[0].seq, kept[1].seq);
    assert_eq!(objects(&h), [hash("same\n")]);
}

#[tokio::test]
async fn a_childs_edit_is_kept_under_its_parents_turn() {
    let task =
        json!({"description": "d", "subagent_type": "w", "prompt": "Write a.txt in this project."});
    let mut h = start(
        &[("a.txt", "old\n")],
        json!({"agent": {"w": {"mode": "subagent", "description": "Writes."}}}),
        vec![
            text("first"),
            calls(&[("t", "task", &task.to_string())]),
            step(&[write("w", "a.txt", "new\n")]),
            text("child done"),
            text("done"),
        ],
    )
    .await;
    h.turn_with("hello", allow).await;
    h.turn_with("go", allow).await;
    let kept = lines(&h);
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!((kept[0].turn, kept[0].message), (2, 2));
    assert_eq!(kept[0].child.as_deref(), Some("w"));
    assert_eq!(kept[0].before, Some(hash("old\n")));
    assert_eq!(kept[0].after, Some(hash("new\n")));
    let chats = std::fs::read_dir(h.dir.path().join("checkpoints")).unwrap();
    assert_eq!(chats.count(), 1, "no folder of the child's");
}

#[tokio::test]
async fn a_cut_edit_leaves_a_line_with_no_after() {
    let mut h = start(
        &[("a.txt", "old\n")],
        json!({}),
        vec![step(&[write("w", "a.txt", "new\n")]), text("done")],
    )
    .await;
    let file = h.project().join("a.txt");
    let events = h
        .turn_with("go", |event| {
            if matches!(event, AgentEvent::PermissionRequested { .. }) {
                // Another program saves the file its own way while the ask is open.
                let other = file.with_extension("tmp");
                std::fs::write(&other, "theirs\n").unwrap();
                std::fs::rename(&other, &file).unwrap();
            }
            allow(event)
        })
        .await;
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AgentEvent::ToolCallFinished { is_error: true, .. }))
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "theirs\n");
    let kept = lines(&h);
    assert_eq!(kept.len(), 1);
    assert!(kept[0].before.is_some() && kept[0].after.is_none());
}

/// What is replaced is what is kept: the person's own save in the file while the ask was open.
#[tokio::test]
async fn an_edit_made_while_the_ask_was_open_is_what_is_kept() {
    let mut h = start(
        &[("a.txt", "old\n")],
        json!({}),
        vec![step(&[write("w", "a.txt", "new\n")]), text("done")],
    )
    .await;
    let file = h.project().join("a.txt");
    h.turn_with("go", |event| {
        if matches!(event, AgentEvent::PermissionRequested { .. }) {
            std::fs::write(&file, "theirs\n").unwrap();
        }
        allow(event)
    })
    .await;
    assert_eq!(lines(&h)[0].before, Some(hash("theirs\n")));
}

#[tokio::test]
async fn a_headless_run_keeps_copies_too() {
    let mut h = start_as(
        &[("a.txt", "old\n")],
        json!({}),
        vec![step(&[write("w", "a.txt", "new\n")]), text("done")],
        false,
    )
    .await;
    h.turn("go").await;
    assert_eq!(lines(&h)[0].before, Some(hash("old\n")));
}

#[tokio::test]
async fn a_file_your_rules_deny_or_ask_about_is_never_kept() {
    let mut h = start(
        &[
            ("gen/a.txt", "a\n"),
            ("private.txt", "b\n"),
            ("c.txt", "c\n"),
        ],
        json!({"permission": {
            "edit": {"gen/*": "ask"},
            "read": {"private.txt": "deny"},
        }}),
        vec![
            step(&[
                write("a", "gen/a.txt", "1\n"),
                write("b", "private.txt", "2\n"),
                write("c", "c.txt", "3\n"),
            ]),
            text("done"),
        ],
    )
    .await;
    h.turn_with("go", allow).await;
    let mut found = left(&h);
    found.sort_by_key(|(path, _)| path.clone());
    let rule = Some(LeftWhy::Rule);
    assert_eq!(
        found,
        [
            ("c.txt".to_owned(), None),
            ("gen/a.txt".to_owned(), rule),
            ("private.txt".to_owned(), rule),
        ]
    );
    assert_eq!(objects(&h), [hash("c\n")]);
}

#[tokio::test]
async fn nothing_in_a_dot_git_folder_is_kept() {
    let paths = [".git/notes.txt", "vendor/lib/.GIT/notes.txt"];
    let files = paths.map(|p| (p, "old\n"));
    let writes = paths.map(|p| write(p, p, "new\n"));
    let mut h = start(&files, json!({}), vec![step(&writes), text("done")]).await;
    h.turn_with("go", allow).await;
    let found = left(&h);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(
        found.iter().all(|(_, why)| *why == Some(LeftWhy::Git)),
        "{found:?}"
    );
    assert!(objects(&h).is_empty());
}

#[tokio::test]
async fn a_file_with_a_second_name_is_never_kept() {
    let mut h = start(
        &[("a.txt", "old\n")],
        json!({}),
        vec![step(&[write("w", "a.txt", "new\n")]), text("done")],
    )
    .await;
    std::fs::hard_link(h.project().join("a.txt"), h.project().join("b.txt")).unwrap();
    h.turn_with("go", allow).await;
    assert_eq!(left(&h), [("a.txt".to_owned(), Some(LeftWhy::Linked))]);
    assert!(objects(&h).is_empty());
}

// The folder itself.

fn store() -> (tempfile::TempDir, SessionStore, Checkpoints) {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore {
        dir: dir.path().join("sessions"),
    };
    let checkpoints = Checkpoints::beside(&store);
    (dir, store, checkpoints)
}

fn found(path: &str, content: &str) -> Found {
    Found {
        path: path.into(),
        mode: Some(0o644),
        content: Ok(Some(content.into())),
        child: None,
    }
}

fn keep(checkpoints: &Checkpoints, session: &str, path: &str, content: &str) -> Line {
    checkpoints.begin(session, 1, 0);
    let (line, said) = checkpoints.keep(found(path, content));
    assert_eq!(said, None);
    line.unwrap()
}

fn redo(state: RedoState, was: &str) -> Redo {
    Redo {
        state,
        what: RewindWhat::All,
        turn: 1,
        turns: 1,
        cut: 0,
        last: None,
        messages: vec![Message::user("said")],
        summaries: Vec::new(),
        summary_index: None,
        todos: Vec::new(),
        journal: Vec::new(),
        lines: Vec::new(),
        notes: vec![("n1".into(), 1)],
        files: vec![RedoFile {
            path: "a.txt".into(),
            was: Some(was.into()),
            mode: Some(0o644),
            now: None,
            done: false,
            writing: false,
        }],
        again: false,
        told: Default::default(),
    }
}

#[test]
fn a_link_in_the_checkpoint_folder_is_refused() {
    let (dir, _, checkpoints) = store();
    let kept = keep(&checkpoints, "ses_1", "a.txt", "one");
    let chat = dir.path().join("checkpoints/ses_1");
    let name = kept.before.unwrap();
    let outside = dir.path().join("outside");
    std::fs::write(&outside, "one").unwrap();

    // An object, then the index.
    std::fs::remove_file(chat.join("objects").join(&name)).unwrap();
    symlink(&outside, chat.join("objects").join(&name)).unwrap();
    assert!(checkpoints.object("ses_1", &name).is_err());
    std::fs::remove_file(chat.join("index.jsonl")).unwrap();
    symlink(&outside, chat.join("index.jsonl")).unwrap();
    assert!(checkpoints.lines("ses_1").is_err());
    assert_eq!(checkpoints.keep(found("b.txt", "two")).0, None);
    assert_eq!(std::fs::read_to_string(&outside).unwrap(), "one");

    // The chat's folder.
    let other = dir.path().join("other");
    std::fs::create_dir(&other).unwrap();
    symlink(&other, dir.path().join("checkpoints/ses_2")).unwrap();
    checkpoints.begin("ses_2", 1, 0);
    let (line, said) = checkpoints.keep(found("a.txt", "one"));
    assert!(line.is_none() && said.is_some());
    assert!(checkpoints.set_note("ses_2", "x").is_err());
    assert_eq!(std::fs::read_dir(&other).unwrap().count(), 0);
    for id in ["", "..", "../sessions", "a/b", "/tmp"] {
        assert!(checkpoints.put(id, b"x").is_err(), "{id}");
        assert!(checkpoints.remove_session(id).is_err(), "{id}");
    }
}

/// R2 (e): a copy that was changed is not put back.
#[test]
fn a_damaged_copy_is_an_error() {
    let (dir, _, checkpoints) = store();
    let name = checkpoints.put("ses_1", b"one").unwrap().unwrap();
    std::fs::write(
        dir.path().join("checkpoints/ses_1/objects").join(&name),
        "two",
    )
    .unwrap();
    assert!(checkpoints.object("ses_1", &name).is_err());
    assert!(checkpoints.object("ses_1", "../index.jsonl").is_err());
    // Kept again, it is whole again.
    checkpoints.put("ses_1", b"one").unwrap();
    assert_eq!(checkpoints.object("ses_1", &name).unwrap(), b"one");
}

#[test]
fn a_line_cut_short_spoils_no_other() {
    use std::io::Write as _;
    let (dir, _, checkpoints) = store();
    keep(&checkpoints, "ses_1", "a.txt", "one");
    let index = dir.path().join("checkpoints/ses_1/index.jsonl");
    let mut file = (std::fs::OpenOptions::new().append(true))
        .open(index)
        .unwrap();
    file.write_all(b"\n{\"turn\":1,\"mess").unwrap();
    let line = keep(&checkpoints, "ses_1", "b.txt", "two");
    checkpoints.wrote(line.clone(), b"three");
    let lines = checkpoints.lines("ses_1").unwrap();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[1].after, Some(hash("three")));
    checkpoints.set_lines("ses_1", &lines[..1]).unwrap();
    assert_eq!(checkpoints.lines("ses_1").unwrap(), lines[..1]);
}

#[test]
fn deleting_a_session_removes_its_checkpoints() {
    let (dir, store, checkpoints) = store();
    for id in ["ses_1", "ses_2"] {
        let session = Session {
            id: id.into(),
            ..Session::default()
        };
        store.save(&session).unwrap();
        keep(&checkpoints, id, "a.txt", "one");
    }
    assert!(store.delete("ses_1").unwrap());
    assert!(!dir.path().join("checkpoints/ses_1").exists());
    assert!(dir.path().join("checkpoints/ses_2").exists());
}

#[test]
fn settling_ends_redo_and_removes_only_what_it_alone_named() {
    let (dir, _, checkpoints) = store();
    let kept = keep(&checkpoints, "ses_1", "a.txt", "kept").before.unwrap();
    let was = checkpoints.put("ses_1", b"was").unwrap().unwrap();
    let dropped = Mutex::new(Vec::new());
    let settle = || {
        checkpoints.settle("ses_1", |records| {
            dropped.lock().unwrap().extend(records.to_vec());
        })
    };
    assert!(!settle().unwrap(), "no going-back");

    // One that has not finished holds everything.
    checkpoints
        .set_redo("ses_1", 1, &redo(RedoState::Started, &was))
        .unwrap();
    assert!(!settle().unwrap());
    let done = redo(RedoState::Done, &was);
    checkpoints.set_redo("ses_1", 1, &done).unwrap();
    checkpoints.set_redo("ses_1", 2, &done).unwrap();
    checkpoints.set_redo("ses_1", 10, &done).unwrap();
    let numbers: Vec<u32> = (checkpoints.redos("ses_1").unwrap().iter())
        .map(|r| r.0)
        .collect();
    assert_eq!(numbers, [1, 2, 10], "in the order of the numbers");
    checkpoints.remove_redo("ses_1", 10).unwrap();
    assert!(dropped.lock().unwrap().is_empty());
    assert!(settle().unwrap());
    assert_eq!(*dropped.lock().unwrap(), [done.clone(), done.clone()]);
    assert!(checkpoints.redos("ses_1").unwrap().is_empty());
    assert!(checkpoints.object("ses_1", &was).is_err());
    assert!(checkpoints.object("ses_1", &kept).is_ok());

    // Stopped between the two halves: Redo is over, and the next start does the rest.
    let was = checkpoints.put("ses_1", b"was").unwrap().unwrap();
    checkpoints.set_redo("ses_1", 1, &done).unwrap();
    let chat = dir.path().join("checkpoints/ses_1");
    std::fs::rename(chat.join("redo"), chat.join("redo.gone")).unwrap();
    assert!(checkpoints.redos("ses_1").unwrap().is_empty());
    assert!(checkpoints.finish("ses_1", &|_: &[Redo]| {}).unwrap());
    assert!(checkpoints.object("ses_1", &was).is_err());
    assert!(!chat.join("redo.gone").exists());

    // A record that cannot be read may be the only copy of something: nothing is dropped.
    checkpoints.set_redo("ses_1", 1, &done).unwrap();
    std::fs::write(chat.join("redo/1.json"), "{").unwrap();
    assert!(settle().is_err());
    assert!(chat.join("redo/1.json").exists());
}

#[test]
fn the_count_and_the_note_are_read_back() {
    let (_dir, _, checkpoints) = store();
    assert_eq!(checkpoints.went_back("ses_1"), None);
    checkpoints.set_went_back("ses_1", 2).unwrap();
    checkpoints.set_went_back("ses_1", 3).unwrap();
    assert_eq!(checkpoints.went_back("ses_1"), Some(3));
    assert_eq!(checkpoints.take_note("ses_1"), None);
    checkpoints.set_note("ses_1", "you went back").unwrap();
    assert_eq!(
        checkpoints.take_note("ses_1").as_deref(),
        Some("you went back")
    );
    assert_eq!(checkpoints.take_note("ses_1"), None);
}

#[test]
fn the_sweep_removes_old_and_orphaned_folders_only() {
    let (dir, store, checkpoints) = store();
    for id in ["ses_open", "ses_chat", "ses_orphan"] {
        if id != "ses_orphan" {
            let session = Session {
                id: id.into(),
                ..Session::default()
            };
            store.save(&session).unwrap();
        }
        keep(&checkpoints, id, "a.txt", "one");
    }
    let now = SystemTime::now();
    let later = now + MAX_AGE + Duration::from_secs(60);
    assert_eq!(checkpoints.sweep(&store, "ses_open", now), ["ses_orphan"]);
    // The index was written since: its chat is in use.
    let index = dir.path().join("checkpoints/ses_chat/index.jsonl");
    let file = std::fs::File::options().write(true).open(index).unwrap();
    file.set_modified(later).unwrap();
    assert!(checkpoints.sweep(&store, "ses_open", later).is_empty());
    file.set_modified(now).unwrap();
    assert_eq!(checkpoints.sweep(&store, "ses_open", later), ["ses_chat"]);
    assert!(dir.path().join("checkpoints/ses_open").exists());
    assert!(dir.path().join("sessions/ses_chat.json").exists());
}

/// A mode that asks about every edit is no rule: nothing of the person's is in the way.
#[tokio::test]
async fn a_mode_that_asks_is_no_rule() {
    for mode in [PermissionMode::Manual, PermissionMode::AcceptEdits] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("project")).unwrap();
        std::fs::write(dir.path().join("project/a.txt"), "old\n").unwrap();
        let provider =
            ScriptedProvider::new(vec![step(&[write("w", "a.txt", "new\n")]), text("done")]);
        let deps = deps(
            dir.path(),
            provider.clone(),
            ToolRegistry::with_builtins(),
            json!({}),
        );
        let mut h = from(deps, provider, dir, mode).await;
        h.turn_with("go", allow).await;
        assert_eq!(lines(&h)[0].before, Some(hash("old\n")), "{mode:?}");
    }
}
