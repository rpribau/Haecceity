//! CH2 (docs/design/CHATS-IN-ONTOLOGY.md §3.3, §3.4, §9.1, §10.4): what a chat changed, used,
//! read and ran reaches the journal and the store, live and by the backfill; secrets and
//! credential shapes are hidden at write; a refused path leaves nothing; an interrupted turn
//! keeps its changes; the team's work record is the same bytes with and without the new rows.
//! Temporary folders only (git runs with `HOME` and its config pointed at them); no model.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use common::*;
use hae_core::knowledge::{CallFacts, KnowledgeCore, Options, chat_observations};
use hae_core::{Session, SessionStore, TraceRecord};
use hae_knowledge::journal::Line;
use hae_knowledge::*;
use hae_protocol::{Message, PermissionMode};
use serde_json::json;

/// `git` in `root` with nothing of the person's: `HOME` and the XDG folders are `home`, no
/// global or system config is read.
fn git(root: &Path, home: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(root)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "alice")
        .env("GIT_AUTHOR_EMAIL", "alice@example.invalid")
        .env("GIT_COMMITTER_NAME", "alice")
        .env("GIT_COMMITTER_EMAIL", "alice@example.invalid")
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn repo(root: &Path, home: &Path) {
    std::fs::create_dir_all(root.join("src")).unwrap();
    git(root, home, &["init", "-q", "-b", "main"]);
    std::fs::write(
        root.join("src/lib.rs"),
        "pub fn one() -> u32 {\n    1\n}\n\npub fn two() -> u32 {\n    2\n}\n",
    )
    .unwrap();
    git(root, home, &["add", "-A"]);
    git(root, home, &["commit", "-qm", "base"]);
}

async fn until(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..400 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("timed out waiting for {what}");
}

fn live_edges(store: &MemStore, src: &str) -> Vec<(Edge, Node)> {
    let Some(node) = store.node(src).unwrap() else {
        return Vec::new();
    };
    (store.edges_of(node.id).unwrap().into_iter())
        .filter(|e| e.src == node.id && e.valid_to.is_none())
        .filter_map(|e| {
            let dst = store.node_by_id(e.dst).unwrap()?;
            Some((e, dst))
        })
        .collect()
}

/// A scripted chat edits a file, creates one and commits through `bash`: the journal holds the
/// turn, both changes with the call, their blobs and the head with the commit made; the store has
/// one `touches` edge per hunk with its lines, `Turn touches Symbol` for the edited function
/// only, and `produced` with `made`.
#[tokio::test]
async fn a_scripted_chat_that_edits_and_commits_leaves_its_trail() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let project = dir.path().join("project");
    repo(&project, &home);
    let lib = project.join("src/lib.rs").display().to_string();
    let new = project.join("src/new.rs").display().to_string();
    let commit = format!(
        "cd {} && touch src/lib.rs src/new.rs && HOME={h} XDG_CONFIG_HOME={h} GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null \
         git -c user.name=alice -c user.email=alice@example.invalid add -A && HOME={h} \
         XDG_CONFIG_HOME={h} GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null git -c \
         user.name=alice -c user.email=alice@example.invalid commit -qm 'chat change'",
        project.display(),
        h = home.display()
    );
    let script = vec![
        calls(&[
            (
                "c1",
                "edit",
                &json!({"filePath": lib, "oldString": "    2\n", "newString": "    let two = 2;\n    two\n"})
                    .to_string(),
            ),
            (
                "c2",
                "write",
                &json!({"filePath": new, "content": "pub fn fresh() {}\n"}).to_string(),
            ),
        ]),
        calls(&[("c3", "bash", &json!({"command": commit, "description": "commit"}).to_string())]),
        text("done"),
    ];
    let provider = ScriptedProvider::new(script);
    let store = Arc::new(MemStore::new());
    let mut deps = deps(
        dir.path(),
        provider.clone(),
        hae_tools::ToolRegistry::with_builtins(),
        json!({}),
    );
    deps.knowledge = Some(store.clone());
    let mut handle = hae_core::spawn_with_mode(deps, PermissionMode::Yolo, true);
    let sid = match recv(&mut handle).await {
        hae_protocol::AgentEvent::SessionStarted { session_id, .. } => session_id,
        other => panic!("{other:?}"),
    };
    let mut h = Harness {
        handle,
        provider,
        dir,
        session_id: sid.clone(),
    };
    h.turn("change two files and commit").await;
    let made = git(&project, &home, &["rev-parse", "HEAD"]);
    // The turn's last job: the worker has run all of its others (T106-009). An edge is no sign of
    // that: a slow start build reads this open chat from disk, and stores some of them first
    // (with the turn's end `unknown`).
    until("the turn's end", || {
        (store.node(&format!("turn:{sid}/1")).unwrap())
            .is_some_and(|n| n.extra["end"] == "completed")
    })
    .await;

    let journal = hae_knowledge::journal::read(&h.dir.path().join(format!("chats/{sid}.jsonl")));
    let session = h.store().load(&sid).unwrap();
    let Some(Line::Turn { turn: 1, message }) = journal.first().cloned() else {
        panic!("{journal:?}");
    };
    match &session.messages[message as usize] {
        Message::User { content, .. } => {
            assert!(content.starts_with("change two files"), "{content}")
        }
        other => panic!("{other:?}"),
    }
    type Seen = (String, ChangeKind, Vec<(u32, u32)>);
    let mut changes: Vec<Seen> = (journal.iter())
        .filter_map(|l| match l {
            Line::Change {
                path, kind, hunks, ..
            } => Some((
                path.clone(),
                *kind,
                hunks.iter().map(|h| (h.start, h.end)).collect(),
            )),
            _ => None,
        })
        .collect();
    // The two calls of the first step run in parallel and are journaled as they finish: compare
    // as a set.
    changes.sort_by_key(|(path, kind, _)| (path.clone(), format!("{kind:?}")));
    // The `bash` call's tree delta names what changed since the scan's start (no lines): both
    // files, which it touches itself. Without that it named them only when the edit and the write
    // had ended within 100 ms before it (T115-001).
    assert_eq!(
        changes,
        [
            ("src/lib.rs".into(), ChangeKind::Changed, vec![]),
            ("src/lib.rs".into(), ChangeKind::Edited, vec![(6, 7)]),
            ("src/new.rs".into(), ChangeKind::Changed, vec![]),
            ("src/new.rs".into(), ChangeKind::Created, vec![(1, 1)]),
        ],
        "{journal:?}"
    );
    let blobs: Vec<&str> = (journal.iter())
        .filter_map(|l| match l {
            Line::Blob { path, .. } => Some(path.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(blobs, ["src/lib.rs", "src/new.rs"]);
    let lib_blob = git(&project, &home, &["rev-parse", "HEAD:src/lib.rs"]);
    assert!(
        journal
            .iter()
            .any(|l| matches!(l, Line::Blob { blob, .. } if *blob == lib_blob))
    );
    assert!(
        journal
            .iter()
            .any(|l| matches!(l, Line::Head { made: m, .. } if *m == [made.clone()])),
        "{journal:?}"
    );
    // The journal holds no prompt, answer or file content.
    let raw = std::fs::read_to_string(h.dir.path().join(format!("chats/{sid}.jsonl"))).unwrap();
    for said in ["change two files", "done", "let two", "fresh"] {
        assert!(!raw.contains(said), "{said} in the journal");
    }

    // The store: per-hunk edges with their lines, the symbol, the commit.
    let lib_edges = touches(&store, &sid, "src/lib.rs");
    // One edge per hunk of the edit, one without lines for the `bash` call; the edit call's
    // line-less `touches` edge has expired (`[A4]`).
    assert_eq!(
        lib_edges,
        [
            (None, None, "changed".to_owned()),
            (Some(6), Some(7), "edited".to_owned())
        ],
    );
    // The `edit` and the `write` run in parallel and are ingested apart: wait for the second.
    until("the created function's edge", || {
        live_edges(&store, &format!("turn:{sid}/1"))
            .iter()
            .any(|(e, n)| e.relation == Relation::Touches && n.key == "sym:src/new.rs::fresh")
    })
    .await;
    let turn = live_edges(&store, &format!("turn:{sid}/1"));
    let mut symbols: Vec<&str> = (turn.iter())
        .filter(|(e, n)| e.relation == Relation::Touches && n.kind == NodeKind::Symbol)
        .map(|(_, n)| n.key.as_str())
        .collect();
    symbols.sort_unstable();
    // The edited function and the created one; not `one`, which no hunk overlaps.
    assert_eq!(
        symbols,
        ["sym:src/lib.rs::two", "sym:src/new.rs::fresh"],
        "{turn:?}"
    );
    let (e, _) = live_edges(&store, &format!("ses:{sid}"))
        .into_iter()
        .find(|(e, n)| e.relation == Relation::Produced && n.key == format!("commit:{made}"))
        .unwrap();
    assert_eq!(e.extra["how"], "made");
    assert_eq!(e.trust, Trust::Structural);
    let _ = h.shutdown().await;
}

/// The live `touches` edges of the chat's calls to `file:<path>`: `(start, end, change)`.
fn touches(store: &MemStore, sid: &str, path: &str) -> Vec<(Option<u32>, Option<u32>, String)> {
    let Some(file) = store.node(&format!("file:{path}")).unwrap() else {
        return Vec::new();
    };
    let mut out: Vec<_> = (store.edges_of(file.id).unwrap().into_iter())
        .filter(|e| e.dst == file.id && e.valid_to.is_none() && e.relation == Relation::Touches)
        .filter(|e| e.evidence.session.as_deref() == Some(sid))
        .filter(|e| {
            store
                .node_by_id(e.src)
                .unwrap()
                .is_some_and(|n| n.kind == NodeKind::Call)
        })
        .map(|e| {
            let change = e.extra[CHANGE_KEY].as_str().unwrap_or("").to_owned();
            (e.evidence.start, e.evidence.end, change)
        })
        .collect();
    out.sort();
    out
}

// --- The core directly: the other facts of a call ---------------------------------------------

fn options(dir: &Path) -> Options {
    std::fs::create_dir_all(dir.join("project")).unwrap();
    Options {
        config: hae_config::KnowledgeConfig::default(),
        project_root: dir.join("project"),
        data_dir: Some(dir.to_path_buf()),
        sessions: Some(SessionStore {
            dir: dir.join("sessions"),
        }),
        secrets: vec!["configured-secret-value-9".into()],
    }
}

fn session(id: &str, project: &Path) -> Session {
    Session {
        id: id.into(),
        agent: "build".into(),
        model: "m".into(),
        project: Some(project.to_path_buf()),
        created_at: 100,
        updated_at: 100,
        ..Session::default()
    }
}

fn call(turn: u32, seq: u32, tool: &str, paths: &[&str], child: Option<&str>) -> TraceRecord {
    serde_json::from_value(json!({
        "kind": "call", "turn": turn, "step": 1, "seq": seq, "call_id": format!("c{seq}"),
        "tool": tool, "class": "other", "paths": paths, "programs": [], "command": null,
        "exit": {"code": 0}, "error_text": false, "truncated": false, "duration_ms": 1,
        "tree": null, "lsp_errors": 0, "child": child,
    }))
    .unwrap()
}

/// An MCP call leaves `ran → mcp:<server>` and nothing of its arguments; a `webfetch` leaves
/// `touches → web:<host><path>` with the query, the user part and a token segment cut; a `task`
/// call leaves the child's session, which contains the child's own calls. Each is in the journal.
#[tokio::test]
async fn servers_pages_and_children_reach_the_store_and_the_journal() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(MemStore::new());
    let (events, _rx) = tokio::sync::mpsc::channel(64);
    let core = KnowledgeCore::new(store.clone(), options(dir.path()), events, None);
    let s = session("ses_f", &dir.path().join("project"));
    core.turn_started(&s, Some(1), "look things up");
    let null = serde_json::Value::Null;
    core.call_with(
        &call(1, 1, "docs_search", &[], None),
        "ses_f",
        CallFacts {
            metadata: &null,
            args: &json!({"query": "planted-mcp-argument"}),
            server: Some("docs".into()),
        },
    );
    core.call_with(
        &call(1, 2, "webfetch", &[], None),
        "ses_f",
        CallFacts {
            metadata: &null,
            args: &json!({"url": concat!("https://bob:pw@Example.org/guide/gh", "p_abcdefghijklmnopqrstuvwxyz0123456789/a?key=planted-query#top")}),
            server: None,
        },
    );
    // The child's own call comes before the `task` call that ran it ends.
    core.call_with(
        &call(1, 3, "read", &[], Some("ses_child")),
        "ses_f",
        CallFacts {
            metadata: &null,
            args: &null,
            server: None,
        },
    );
    core.call_with(
        &call(1, 4, "task", &[], None),
        "ses_f",
        CallFacts {
            metadata: &json!({"session_id": "ses_child", "agent": "explore"}),
            args: &json!({"description": "find the export code", "prompt": "long prompt"}),
            server: None,
        },
    );
    core.settled().await;
    let ran = live_edges(&store, "call:ses_f/1/1");
    assert!(ran.iter().any(|(e, n)| e.relation == Relation::Ran
        && n.key == "mcp:docs"
        && n.kind == NodeKind::McpServer));
    let page = live_edges(&store, "call:ses_f/1/2");
    let web: Vec<&str> = (page.iter())
        .filter(|(_, n)| n.kind == NodeKind::WebPage)
        .map(|(_, n)| n.key.as_str())
        .collect();
    assert_eq!(web, ["web:example.org/guide/***/a"]);
    let task = live_edges(&store, "call:ses_f/1/4");
    let (_, child) = task
        .iter()
        .find(|(e, n)| e.relation == Relation::Contains && n.kind == NodeKind::Session)
        .unwrap();
    assert_eq!(child.key, "ses:ses_child");
    assert_eq!(child.label, "explore: find the export code");
    assert_eq!(child.extra["parent_call"], "call:ses_f/1/4");
    let inside = live_edges(&store, "ses:ses_child");
    assert!(
        inside
            .iter()
            .any(|(e, n)| e.relation == Relation::Contains && n.key == "call:ses_f/1/3")
    );
    let journal = std::fs::read_to_string(dir.path().join("chats/ses_f.jsonl")).unwrap();
    assert!(
        journal.contains(r#"{"t":"used","turn":1,"seq":1,"server":"docs"}"#),
        "{journal}"
    );
    assert!(
        journal.contains(r#""host":"example.org","path":"/guide/***/a""#),
        "{journal}"
    );
    assert!(
        journal
            .contains(r#""session":"ses_child","agent":"explore","task":"find the export code""#)
    );
    for planted in [
        "planted-mcp-argument",
        "planted-query",
        "ghp_",
        "bob",
        "long prompt",
    ] {
        assert!(!journal.contains(planted), "{planted} in the journal");
    }
}

/// SA7d: every child of a batch is linked to its call in the journal and the store, each with its
/// own agent and task (scrubbed whole, before any cut), and holds its own calls; a refused item
/// (no record) gives none.
#[tokio::test]
async fn every_child_of_a_batch_is_linked() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("p");
    std::fs::create_dir(&project).unwrap();
    let store = Arc::new(MemStore::new());
    let (events, _rx) = tokio::sync::mpsc::channel(64);
    let core = KnowledgeCore::new(store.clone(), options(dir.path()), events, None);
    core.turn_started(&session("ses_b", &project), Some(1), "look in three places");
    let null = serde_json::Value::Null;
    for (seq, child) in [(1, "ses_b0"), (2, "ses_b2")] {
        core.call_with(
            &call(1, seq, "read", &[], Some(child)),
            "ses_b",
            CallFacts {
                metadata: &null,
                args: &null,
                server: None,
            },
        );
    }
    let secret = concat!("gh", "p_PlantedUnknownToken0123456789abcdefXYZ");
    let args = json!({"tasks": [
        {"prompt": "Find the export code.", "subagent_type": "explore"},
        {"prompt": "Short", "subagent_type": "explore"},
        {"prompt": format!("Read what the docs say, with {secret}"), "subagent_type": "docs"},
    ]});
    let cut: String = args["tasks"][2]["prompt"]
        .as_str()
        .unwrap()
        .chars()
        .take(40)
        .collect();
    core.call_with(
        &call(1, 3, "task", &[], None),
        "ses_b",
        CallFacts {
            metadata: &json!({"session_id": "ses_b0", "agent": "explore", "children": [
                {"session": "ses_b0", "agent": "explore", "label": "Find the export code.", "item": 0},
                {"session": "ses_b2", "agent": "docs", "label": cut, "item": 2},
                {"session": "../x", "agent": "docs", "item": 1},
            ]}),
            args: &args,
            server: None,
        },
    );
    core.settled().await;
    let children = |store: &MemStore| {
        let mut found: Vec<(String, String)> = (live_edges(store, "call:ses_b/1/3").iter())
            .filter(|(e, n)| e.relation == Relation::Contains && n.kind == NodeKind::Session)
            .map(|(_, n)| (n.key.clone(), n.label.clone()))
            .collect();
        found.sort();
        found
    };
    let found = children(&store);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(
        found[0],
        ("ses:ses_b0".into(), "explore: Find the export code.".into())
    );
    assert!(
        found[1].0 == "ses:ses_b2" && found[1].1.starts_with("docs: Read what the docs say"),
        "{found:?}"
    );
    for (child, seq) in [("ses:ses_b0", 1), ("ses:ses_b2", 2)] {
        let own = format!("call:ses_b/1/{seq}");
        assert!(
            live_edges(&store, child).iter().any(|(_, n)| n.key == own),
            "{child}"
        );
    }
    let journal = std::fs::read_to_string(dir.path().join("chats/ses_b.jsonl")).unwrap();
    assert_eq!(journal.matches(r#""t":"child""#).count(), 2, "{journal}");
    assert!(!journal.contains("ghp_"), "{journal}");
}

/// `.env` and a path the walk ignores give no change, no journal line and no node.
#[tokio::test]
async fn a_refused_path_leaves_no_change() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join(".gitignore"), "ignored.txt\n").unwrap();
    let store = Arc::new(MemStore::new());
    let (events, _rx) = tokio::sync::mpsc::channel(64);
    let core = KnowledgeCore::new(store.clone(), options(dir.path()), events, None);
    core.turn_started(&session("ses_r", &project), Some(1), "write secrets");
    let diff = "--- .env\n+++ .env\n@@ -0,0 +1,1 @@\n+TOKEN=x\n";
    for (seq, path) in [(1, ".env"), (2, "ignored.txt")] {
        core.call_with(
            &call(1, seq, "write", &[path], None),
            "ses_r",
            CallFacts {
                metadata: &json!({"exists": false, "diff": diff}),
                args: &serde_json::Value::Null,
                server: None,
            },
        );
    }
    core.turn_finished("completed", "ok", false);
    core.settled().await;
    let journal = std::fs::read_to_string(dir.path().join("chats/ses_r.jsonl")).unwrap_or_default();
    assert!(
        !journal.contains(".env") && !journal.contains("ignored"),
        "{journal}"
    );
    assert!(store.node("file:.env").unwrap().is_none());
    assert!(store.node("file:ignored.txt").unwrap().is_none());
}

/// `[A5]` A turn that never ends keeps its changes: they are in the journal with their call,
/// and a backfill of the chat (no session-file diff) reads them from there.
#[tokio::test]
async fn an_interrupted_turn_keeps_its_changes() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir_all(project.join("src")).unwrap();
    std::fs::write(project.join("src/a.rs"), "fn a() {}\nfn b() {}\n").unwrap();
    let store = Arc::new(MemStore::new());
    let (events, _rx) = tokio::sync::mpsc::channel(64);
    let core = KnowledgeCore::new(store.clone(), options(dir.path()), events, None);
    let s = session("ses_i", &project);
    core.turn_started(&s, Some(1), "edit then crash");
    let diff = "--- src/a.rs\n+++ src/a.rs\n@@ -1,1 +1,2 @@\n fn a() {}\n+fn b() {}\n";
    core.call_with(
        &call(1, 1, "edit", &["src/a.rs"], None),
        "ses_i",
        CallFacts {
            metadata: &json!({"diff": diff}),
            args: &serde_json::Value::Null,
            server: None,
        },
    );
    core.settled().await;
    // No `turn_finished`: Ctrl+C, a crash or a provider error.
    let journal = hae_knowledge::journal::read(&dir.path().join("chats/ses_i.jsonl"));
    assert!(
        matches!(&journal[1], Line::Change { path, hunks, .. } if path == "src/a.rs"
        && hunks.len() == 1 && hunks[0].start == 2)
    );
    // A fresh store, rebuilt from the files: the session file holds no diff, the journal does.
    let mut saved = s.clone();
    saved.messages = vec![Message::user("edit then crash")];
    let records = [call(1, 1, "edit", &["src/a.rs"], None)];
    let os = chat_observations(&saved, &records, &journal, &project, &|_| true, &[]);
    assert!(
        os.iter().any(
            |o| matches!(o, Observation::Change { path, hunks, blob: None, .. }
        if path == "src/a.rs" && hunks[0].start == 2)
        ),
        "{os:?}"
    );
}

/// A chat recorded before 0.3.1 (no journal) gets the hunks of the diff its session file kept,
/// the page of a `webfetch` argument and the child of a `Subagent` record; no blob.
#[test]
fn an_older_chat_gets_lines_pages_and_children_from_its_files() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = session("ses_old", dir.path());
    let assistant = |calls: Vec<hae_protocol::ToolCall>| Message::Assistant {
        content: None,
        reasoning: None,
        tool_calls: calls,
    };
    let tc = |id: &str, name: &str, args: serde_json::Value| hae_protocol::ToolCall {
        id: id.into(),
        name: name.into(),
        arguments: args.to_string(),
    };
    s.messages = vec![
        Message::user("fix it"),
        assistant(vec![
            tc("c1", "edit", json!({"filePath": "/p/src/a.rs"})),
            tc(
                "c2",
                "webfetch",
                json!({"url": "https://docs.example.org/x?q=1"}),
            ),
            tc(
                "c3",
                "task",
                json!({"subagent_type": "explore", "description": "map it"}),
            ),
        ]),
        Message::Tool {
            tool_call_id: "c1".into(),
            content: "Edit applied successfully.".into(),
            is_error: false,
            metadata: json!({"title": "src/a.rs", "diff": "--- src/a.rs\n+++ src/a.rs\n@@ -3,4 +3,5 @@\n a\n b\n c\n+d\n e\n"}),
        },
        Message::Assistant {
            content: Some("fixed".into()),
            reasoning: None,
            tool_calls: Vec::new(),
        },
    ];
    let subagent: TraceRecord = serde_json::from_value(json!({
        "kind": "subagent", "turn": 1, "step": 1, "call_id": "c3", "session": "ses_kid",
        "end": "completed", "evidence": null,
    }))
    .unwrap();
    let records = vec![
        call(1, 1, "edit", &["src/a.rs"], None),
        call(1, 2, "webfetch", &[], None),
        call(1, 3, "task", &[], None),
        subagent,
    ];
    let os = chat_observations(&s, &records, &[], dir.path(), &|_| true, &[]);
    let change = os.iter().find_map(|o| match o {
        Observation::Change {
            path,
            hunks,
            blob,
            kind,
            ..
        } => Some((path, hunks, blob, kind)),
        _ => None,
    });
    let (path, hunks, blob, kind) = change.unwrap();
    assert_eq!(
        (path.as_str(), *kind, blob),
        ("src/a.rs", ChangeKind::Edited, &None)
    );
    assert_eq!((hunks[0].start, hunks[0].end), (6, 6));
    assert!(
        os.iter()
            .any(|o| matches!(o, Observation::Page { host, path, .. }
        if host == "docs.example.org" && path == "/x"))
    );
    assert!(os.iter().any(
        |o| matches!(o, Observation::Child { child, agent, task, seq: 3, .. }
        if child == "ses_kid" && agent == "explore" && task == "map it")
    ));
    assert!(!os.iter().any(|o| matches!(o, Observation::Head { .. })));
}

/// SA7d: the same for a batch: each child of the trace gets the agent and the task of its item.
#[test]
fn an_older_chats_batch_gives_every_child_its_own_task() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = session("ses_old", dir.path());
    let args = json!({"tasks": [
        {"prompt": "Find the parser.", "subagent_type": "explore"},
        {"prompt": "Read the docs."},
    ]});
    s.messages = vec![
        Message::user("look"),
        Message::Assistant {
            content: None,
            reasoning: None,
            tool_calls: vec![hae_protocol::ToolCall {
                id: "c1".into(),
                name: "task".into(),
                arguments: args.to_string(),
            }],
        },
        Message::Tool {
            tool_call_id: "c1".into(),
            content: "two reports".into(),
            is_error: false,
            metadata: json!({"title": "2 tasks", "children": [
                {"session": "ses_k0", "agent": "explore", "item": 0},
                {"session": "ses_k1", "agent": "docs", "item": 1},
            ]}),
        },
    ];
    let child = |session: &str| -> TraceRecord {
        serde_json::from_value(json!({
            "kind": "subagent", "turn": 1, "step": 1, "call_id": "c1", "session": session,
            "end": "completed", "evidence": null,
        }))
        .unwrap()
    };
    // The second child ended first.
    let records = vec![
        child("ses_k1"),
        child("ses_k0"),
        call(1, 1, "task", &[], None),
    ];
    let os = chat_observations(&s, &records, &[], dir.path(), &|_| true, &[]);
    let found: Vec<[&str; 3]> = (os.iter())
        .filter_map(|o| match o {
            Observation::Child {
                child, agent, task, ..
            } => Some([child.as_str(), agent, task]),
            _ => None,
        })
        .collect();
    assert_eq!(
        found,
        [
            ["ses_k1", "docs", "Read the docs."],
            ["ses_k0", "explore", "Find the parser."],
        ]
    );
}

/// `[A2]` A chat with a journal is numbered by its `turn` lines: a user message the engine saved
/// that is not a turn (here a hook's text without the reminder frame) is not counted.
#[test]
fn the_journal_numbers_the_turns() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = session("ses_n", dir.path());
    let user = |t: &str| Message::user(t);
    let answer = |t: &str| Message::Assistant {
        content: Some(t.into()),
        reasoning: None,
        tool_calls: Vec::new(),
    };
    s.messages = vec![
        user("first prompt"),
        answer("a1"),
        user("<system-reminder>\nkeep going\n</system-reminder>"),
        answer("a1b"),
        user("hook says the tests fail"),
        answer("a1c"),
        user("second prompt"),
        answer("a2"),
    ];
    let journal = [
        Line::Turn {
            turn: 1,
            message: 0,
        },
        Line::Turn {
            turn: 2,
            message: 6,
        },
    ];
    let os = chat_observations(&s, &[], &journal, dir.path(), &|_| true, &[]);
    let turns: Vec<(u32, String, String)> = (os.iter())
        .filter_map(|o| match o {
            Observation::TurnFinished {
                turn,
                prompt,
                answer,
                ..
            } => Some((*turn, prompt.clone(), answer.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(
        turns,
        [
            (1, "first prompt".into(), "a1c".into()),
            (2, "second prompt".into(), "a2".into())
        ]
    );
}

// --- Secrets at write (§9.1, `[A21]`) -----------------------------------------------------------

/// A turn holding a configured secret, a stored model key, a stored forge sign-in token and an
/// unknown `ghp_…`-shaped token, in its prompt, its answer, a call's command and a tool's
/// arguments: none of them is in the store's file (its search index included), its log, or the
/// chat's journal.
#[tokio::test]
async fn planted_secrets_are_hidden_in_the_store_the_index_and_the_journal() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    let configured = "configured-secret-value-9";
    let model_key = concat!("nva", "pi-PlantedStoredModelKey0123456789abcdef");
    let forge = "f00dbabe0123456789abcdef0123456789abcdef";
    let unknown = concat!("gh", "p_PlantedUnknownToken0123456789abcdefXYZ");
    // A forge sign-in as `hae-forge` keeps it (0600).
    let auth = dir.path().join("forge-auth/gitea.example.org");
    std::fs::create_dir_all(&auth).unwrap();
    let token_file = auth.join("alice.json");
    std::fs::write(
        &token_file,
        json!({"host": "gitea.example.org", "login": "alice", "access_token": forge}).to_string(),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&token_file, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let store_dir = dir.path().join("store");
    let store: Arc<dyn Store> = Arc::new(SqliteStore::open(&store_dir, &project, 1).unwrap());
    let mut opts = options(dir.path());
    // The stored model key reaches the core as every `secrets_of` value does (FR5).
    opts.secrets.push(model_key.into());
    let (events, _rx) = tokio::sync::mpsc::channel(64);
    let core = KnowledgeCore::new(store.clone(), opts, events, None);
    let all = format!("{configured} {model_key} {forge} {unknown}");
    let s = session("ses_s", &project);
    core.turn_started(&s, Some(1), &format!("my keys are {all} please use them"));
    let mut bash = call(1, 1, "bash", &[], None);
    if let TraceRecord::Call { command, .. } = &mut bash {
        *command = Some(format!(
            "curl -H 'x: {unknown}' https://example.org/{forge}"
        ));
    }
    core.call_with(
        &bash,
        "ses_s",
        CallFacts {
            metadata: &serde_json::Value::Null,
            args: &serde_json::Value::Null,
            server: None,
        },
    );
    core.call_with(
        &call(1, 2, "task", &[], None),
        "ses_s",
        CallFacts {
            metadata: &json!({"session_id": "ses_s_child", "agent": "explore"}),
            args: &json!({"description": format!("use {unknown} and {forge}")}),
            server: None,
        },
    );
    core.call_with(
        &call(1, 3, "webfetch", &[], None),
        "ses_s",
        CallFacts {
            metadata: &serde_json::Value::Null,
            args: &json!({"url": format!("https://example.org/share/{forge}/{configured}")}),
            server: None,
        },
    );
    core.turn_finished("completed", &format!("I used {all} as asked"), false);
    core.title_changed("ses_s", &format!("keys {unknown}"));
    core.settled().await;
    drop(core);
    drop(store);
    let mut files: Vec<PathBuf> = std::fs::read_dir(&store_dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    files.push(dir.path().join("chats/ses_s.jsonl"));
    assert!(
        files.iter().any(|f| f.ends_with("core.sqlite")),
        "{files:?}"
    );
    for file in &files {
        let bytes = std::fs::read(file).unwrap_or_default();
        let text = String::from_utf8_lossy(&bytes);
        for planted in [configured, model_key, forge, unknown] {
            assert!(!text.contains(planted), "{planted} in {}", file.display());
            // Lower-cased, as the search index keeps words.
            assert!(
                !text.contains(&planted.to_lowercase()),
                "{planted} (lower) in {}",
                file.display()
            );
        }
    }
    // What was said is kept, only the secrets went.
    let reopened = SqliteStore::open(&store_dir, &project, 2).unwrap();
    let turn = reopened.node("turn:ses_s/1").unwrap().unwrap();
    assert!(
        turn.text.contains("please use them") && turn.text.contains("as asked"),
        "{}",
        turn.text
    );
}

// --- The work record (`[A10]`, as the owner changed it on 2026-12-27, T98-004) ------------------

/// Which of the rows CH2 adds may enter the work record, with every chat key off: the commits
/// `made` and `carried`, and the word `created`. Every other byte is the one built without them,
/// so no page, server, child chat, line range, blob or `probable` commit leaves.
#[test]
fn the_work_record_takes_these_facts_of_the_chat_and_no_other() {
    use hae_team::packet::{Level, PacketInput, build, view};
    let store = MemStore::new();
    let sha = "3f9c1a2e00000000000000000000000000000001";
    let mut history = Batch::default();
    let node = |key: &str, kind: NodeKind, label: &str, at: u64| NewNode {
        key: key.into(),
        kind,
        label: label.into(),
        text: String::new(),
        origin: Origin::Det,
        source: "git".into(),
        confidence: 1.0,
        evidence: Evidence::default(),
        valid_from: at,
        extra: json!({}),
        trust: Trust::Structural,
        author: None,
        packet: None,
    };
    history
        .nodes
        .push(node("history:.", NodeKind::History, "History", 100));
    history.nodes.push(node(
        &format!("commit:{sha}"),
        NodeKind::Commit,
        "fix the export",
        150,
    ));
    // The first commit of `src/b.rs` after the chat, with other content: `probable`.
    let guess = "3f9c1a2e00000000000000000000000000000003";
    history.nodes.push(node(
        &format!("commit:{guess}"),
        NodeKind::Commit,
        "someone else's",
        250,
    ));
    for file in ["a.rs", "b.rs"] {
        history.nodes.push(NewNode {
            evidence: Evidence {
                path: Some(format!("src/{file}")),
                ..Evidence::default()
            },
            ..node(&format!("file:src/{file}"), NodeKind::File, file, 100)
        });
    }
    let edge = |src: &str, dst: &str, relation: Relation, extra: serde_json::Value| NewEdge {
        src_key: src.into(),
        dst_key: dst.into(),
        relation,
        origin: Origin::Det,
        source: "git".into(),
        confidence: 1.0,
        evidence: Evidence::default(),
        valid_from: 150,
        trust: Trust::Structural,
        author: None,
        packet: None,
        extra,
    };
    history.edges.push(edge(
        "history:.",
        &format!("commit:{sha}"),
        Relation::Contains,
        json!({}),
    ));
    history.edges.push(edge(
        &format!("commit:{sha}"),
        "file:src/a.rs",
        Relation::Touches,
        json!({"blob": "b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1"}),
    ));
    history.edges.push(edge(
        "history:.",
        &format!("commit:{guess}"),
        Relation::Contains,
        json!({}),
    ));
    history.edges.push(edge(
        &format!("commit:{guess}"),
        "file:src/b.rs",
        Relation::Touches,
        json!({"blob": "c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3"}),
    ));
    let ident = hae_knowledge::extract::git::Identity {
        repository: "repo:github.com/acme/billing".into(),
        label: "acme/billing".into(),
        remote: Some("github.com/acme/billing".into()),
        branch: Some("main".into()),
        head: Some(sha.into()),
        default_branch: Some("main".into()),
        base: None,
    };
    store.apply(history, 100).unwrap();
    let base = [
        Observation::SessionStarted {
            session: "s1".into(),
            title: Some("Fix the invoice export timeout".into()),
            project_root: "/p".into(),
            at: 100,
        },
        Observation::TurnStarted {
            session: "s1".into(),
            turn: 1,
            prompt: "fix the timeout".into(),
            at: 100,
        },
        serde_json::from_value(json!({
            "observation": "call", "session": "s1", "turn": 1, "step": 1, "seq": 1,
            "tool": "edit", "class": "change", "paths": ["src/a.rs"], "changed": [],
            "refused": [], "programs": [], "command": null, "exit": "", "is_error": false,
            "at": 120, "child": null,
        }))
        .unwrap(),
        serde_json::from_value(json!({
            "observation": "call", "session": "s1", "turn": 1, "step": 1, "seq": 2,
            "tool": "write", "class": "change", "paths": ["src/b.rs"], "changed": [],
            "refused": [], "programs": [], "command": null, "exit": "", "is_error": false,
            "at": 121, "child": null,
        }))
        .unwrap(),
        Observation::TurnFinished {
            session: "s1".into(),
            turn: 1,
            end: "completed".into(),
            answer: "fixed".into(),
            at: 200,
            prompt: "fix the timeout".into(),
        },
    ];
    for o in &base {
        store.apply(observe(o, &[]), 200).unwrap();
    }
    store
        .apply(
            hae_knowledge::extract::git::identity_batch(&ident, Some("s1"), 100),
            200,
        )
        .unwrap();
    let scope = hae_team::Scope {
        organizations: vec!["github.com/acme".into()],
        repositories: vec![],
    };
    let input = PacketInput {
        session: "s1",
        team_hash: "0123456789abcdef",
        author: "acct:github.com/alice",
        key_fingerprint: "SHA256:alice",
        level: Level::Notes,
        redact: &[],
        redact_labels: &[],
        secrets: &[],
        vocabulary: None,
        scope: &scope,
        ended: None,
        now: 300,
    };
    // The packet's id is new at every build.
    let record = |store: &MemStore| {
        let text = view(&build(store, &input).unwrap());
        let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
        v["id"] = json!("<id>");
        v
    };
    let before = record(&store);
    assert_eq!(before["commits"], json!([sha]), "dated inside the chat");
    let made = "3f9c1a2e00000000000000000000000000000002";
    let rows = [
        Observation::Change {
            session: "s1".into(),
            turn: 1,
            seq: 1,
            path: "src/a.rs".into(),
            kind: ChangeKind::Edited,
            hunks: vec![Hunk {
                start: 40,
                end: 61,
                lines: 22,
                fp: Some("9f2a41c07d3e8b15".into()),
            }],
            blob: Some("b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1".into()),
            bytes: Some(900),
            at: 120,
        },
        Observation::Change {
            session: "s1".into(),
            turn: 1,
            seq: 2,
            path: "src/b.rs".into(),
            kind: ChangeKind::Created,
            hunks: vec![],
            blob: Some("b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2".into()),
            bytes: Some(900),
            at: 121,
        },
        Observation::Head {
            session: "s1".into(),
            turn: 1,
            made: vec![made.into()],
            at: 200,
        },
        Observation::Used {
            session: "s1".into(),
            turn: 1,
            seq: 1,
            server: "docs".into(),
            at: 120,
        },
        Observation::Page {
            session: "s1".into(),
            turn: 1,
            seq: 1,
            host: "docs.example.org".into(),
            path: "/x".into(),
            at: 120,
        },
        Observation::Child {
            session: "s1".into(),
            turn: 1,
            seq: 1,
            child: "s1_kid".into(),
            agent: "explore".into(),
            task: "map it".into(),
            at: 120,
        },
    ];
    for o in &rows {
        store.apply(observe(o, &[]), 200).unwrap();
    }
    store
        .apply(
            Batch {
                derive: vec![Derive::Produced { session: None }],
                ..Batch::default()
            },
            200,
        )
        .unwrap();
    // The rows are there: the test would prove nothing otherwise.
    let ses = store.node("ses:s1").unwrap().unwrap();
    let produced: Vec<String> = (store.edges_of(ses.id).unwrap().into_iter())
        .filter(|e| e.relation == Relation::Produced && e.valid_to.is_none())
        .map(|e| e.extra["how"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(produced.len(), 3, "{produced:?}");
    for how in ["carried", "made", "probable"] {
        assert!(produced.contains(&how.to_owned()), "{produced:?}");
    }
    let after = record(&store);
    let mut expected = before;
    let mut commits: Vec<&str> = (after["commits"].as_array().unwrap().iter())
        .filter_map(|c| c.as_str())
        .collect();
    commits.sort_unstable();
    assert_eq!(commits, [sha, made]);
    expected["commits"] = after["commits"].clone();
    assert_eq!(expected["touched"][1]["path"], "src/b.rs");
    expected["touched"][1]["change"] = json!("created");
    assert_eq!(expected, after);
}

// --- `made` only for commits a turn created (`[A6]`) --------------------------------------------

fn git_call(seq: u32, command: &str) -> TraceRecord {
    let mut r = call(1, seq, "bash", &[], None);
    if let TraceRecord::Call {
        programs,
        command: c,
        turn,
        ..
    } = &mut r
    {
        *programs = vec!["git".into()];
        *c = Some(command.into());
        *turn = 0; // set by the caller
    }
    r
}

fn in_turn(mut r: TraceRecord, n: u32) -> TraceRecord {
    if let TraceRecord::Call { turn, .. } = &mut r {
        *turn = n;
    }
    r
}

/// A `git pull` moves the head over commits the turn did not create: no `made`. A `git commit`
/// in the next turn makes its commit `made`.
#[tokio::test]
async fn a_pull_makes_nothing_and_a_commit_is_made() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let project = dir.path().join("project");
    repo(&project, &home);
    let store = Arc::new(MemStore::new());
    let (events, _rx) = tokio::sync::mpsc::channel(64);
    let core = KnowledgeCore::new(store.clone(), options(dir.path()), events, None);
    let s = session("ses_g", &project);
    let null = serde_json::Value::Null;
    let facts = || CallFacts {
        metadata: &null,
        args: &null,
        server: None,
    };

    core.turn_started(&s, Some(1), "pull");
    std::fs::write(project.join("theirs.txt"), "a teammate's work\n").unwrap();
    git(&project, &home, &["add", "-A"]);
    git(&project, &home, &["commit", "-qm", "theirs"]);
    let theirs = git(&project, &home, &["rev-parse", "HEAD"]);
    core.call_with(
        &in_turn(git_call(1, "git pull --rebase"), 1),
        "ses_g",
        facts(),
    );
    core.turn_finished("completed", "pulled", false);
    core.settled().await;

    core.turn_started(&s, Some(2), "commit");
    std::fs::write(project.join("mine.txt"), "the chat's work\n").unwrap();
    git(&project, &home, &["add", "-A"]);
    git(&project, &home, &["commit", "-qm", "mine"]);
    let mine = git(&project, &home, &["rev-parse", "HEAD"]);
    core.call_with(
        &in_turn(git_call(2, "git commit -am mine"), 2),
        "ses_g",
        facts(),
    );
    core.turn_finished("completed", "committed", false);
    core.settled().await;

    let journal = hae_knowledge::journal::read(&dir.path().join("chats/ses_g.jsonl"));
    let heads: Vec<(u32, Vec<String>)> = (journal.iter())
        .filter_map(|l| match l {
            Line::Head { turn, made, .. } => Some((*turn, made.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(heads, [(1, vec![]), (2, vec![mine.clone()])], "{journal:?}");
    let made: Vec<String> = live_edges(&store, "ses:ses_g")
        .into_iter()
        .filter(|(e, _)| e.relation == Relation::Produced)
        .map(|(e, n)| format!("{} {}", n.key, e.extra["how"].as_str().unwrap_or("")))
        .collect();
    assert_eq!(made, [format!("commit:{mine} made")]);
    assert!(!made.iter().any(|m| m.contains(&theirs)));
}

// --- The backfill (§10.4) -------------------------------------------------------------------------

fn saved(id: &str, project: &Path, turns: usize, text: &dyn Fn(usize, usize) -> String) -> Session {
    let mut s = session(id, project);
    for t in 0..turns {
        s.messages.push(Message::user(text(t, 0)));
        s.messages.push(Message::Assistant {
            content: Some(text(t, 1)),
            reasoning: None,
            tool_calls: Vec::new(),
        });
    }
    s
}

fn core_on(
    dir: &Path,
    store: Arc<dyn Store>,
    config: hae_config::KnowledgeConfig,
) -> Arc<KnowledgeCore> {
    let mut opts = options(dir);
    opts.config = config;
    let (events, _rx) = tokio::sync::mpsc::channel(1024);
    KnowledgeCore::new(store, opts, events, None)
}

/// The 60 s budget (an injected clock): the first build reads the first page and stops; the next
/// build reads the rest and nothing twice.
#[tokio::test]
async fn the_backfill_stops_at_its_budget_and_the_next_build_resumes() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    let sessions = SessionStore {
        dir: dir.path().join("sessions"),
    };
    for i in 0..60 {
        let mut s = saved(&format!("ses_{i:03}"), &project, 1, &|_, side| {
            format!("side {side}")
        });
        s.updated_at = 1000 + i;
        sessions.save(&s).unwrap();
    }
    let store = Arc::new(MemStore::new());
    let calls = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let ticks = calls.clone();
    // One call at the start, one before each chat: past the first page the budget is spent.
    let clock: hae_core::knowledge::Clock =
        Arc::new(
            move || match ticks.fetch_add(1, std::sync::atomic::Ordering::SeqCst) {
                0..=50 => 0,
                _ => 61_000,
            },
        );
    let core = core_on(dir.path(), store.clone(), Default::default()).with_clock(clock);
    core.build(None);
    core.settled().await;
    let read = |store: &MemStore| {
        (0..60)
            .filter(|i| {
                store
                    .session_seen(&format!("ses_{i:03}"))
                    .unwrap()
                    .is_some()
            })
            .count()
    };
    assert_eq!(read(&store), 50);
    let core = core_on(dir.path(), store.clone(), Default::default());
    core.build(None);
    core.settled().await;
    assert_eq!(read(&store), 60);
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 52);
}

/// The newest `long_chats` chats keep the long form, the others the short one; a chat that
/// stops being among the newest is read again, short.
#[tokio::test]
async fn the_newest_chats_are_long_and_a_chat_that_ages_out_goes_short() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    let sessions = SessionStore {
        dir: dir.path().join("sessions"),
    };
    let long = |_: usize, side: usize| format!("{side} {}", "word ".repeat(400));
    let mut a = saved("ses_a", &project, 1, &long);
    a.updated_at = 1;
    sessions.save(&a).unwrap();
    let mut config = hae_config::KnowledgeConfig::default();
    config.chats.long_chats = 1;
    let store = Arc::new(MemStore::new());
    let build = |store: Arc<MemStore>| {
        let core = core_on(dir.path(), store, config.clone());
        async move {
            core.build(None);
            core.settled().await;
        }
    };
    build(store.clone()).await;
    let text = |id: &str| store.node(&format!("turn:{id}/1")).unwrap().unwrap().text;
    assert!(
        text("ses_a").chars().count() > 2000,
        "long form: {}",
        text("ses_a").len()
    );
    assert_eq!(store.session_form("ses_a").unwrap(), Some(form::LONG));
    let mut b = saved("ses_b", &project, 1, &long);
    b.updated_at = 2;
    sessions.save(&b).unwrap();
    build(store.clone()).await;
    assert_eq!(store.session_form("ses_b").unwrap(), Some(form::LONG));
    assert_eq!(store.session_form("ses_a").unwrap(), Some(form::SHORT));
    // 300 + 300 and the blank line between them.
    assert!(
        text("ses_a").chars().count() <= 610,
        "short again: {}",
        text("ses_a").len()
    );
}

// --- The size test (§9.6, `[A23]`) ----------------------------------------------------------------

/// 500 chats of 20 full turns (1 200 + 1 200 characters each, so the newest 200 fill their
/// 48 000-character budget), backfilled into a real `SqliteStore` at `long_chats: 200` and at
/// `long_chats: 0`: the long form adds less than 32 MiB, for text of dictionary words and for
/// text of words that never repeat. The figures (and chats per second) are printed for the
/// notes. `cargo test -p hae-core --release --test chats_ingest -- --ignored --nocapture size`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "measures (minutes): run by hand, figures go to docs/design/notes/CH2.md"]
async fn size_of_the_long_form_on_500_chats() {
    use sha2::Digest;
    const MIB: f64 = 1024.0 * 1024.0;
    let words: Vec<String> = {
        let syllables = [
            "ka", "lo", "mi", "ne", "su", "ta", "ri", "po", "ve", "do", "an", "el",
        ];
        (0..2000)
            .map(|i: usize| {
                (0..3)
                    .map(|k| syllables[(i * 7 + k * 5 + i / 12) % 12])
                    .collect::<String>()
                    + &(i % 97).to_string()
            })
            .collect()
    };
    let dictionary = move |chat: usize, turn: usize, side: usize| -> String {
        let mut out = String::new();
        let mut n = chat * 7919 + turn * 104_729 + side * 13;
        while out.len() < 1200 {
            n = n
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            out.push_str(&words[(n >> 33) % words.len()]);
            out.push(' ');
        }
        out.chars().take(1200).collect()
    };
    let unique = |chat: usize, turn: usize, side: usize| -> String {
        let mut out = String::new();
        let mut i = 0;
        while out.len() < 1200 {
            let h = sha2::Sha256::digest(format!("{chat}/{turn}/{side}/{i}").as_bytes());
            out.push_str(&format!("{:x} ", h)[..17]);
            i += 1;
        }
        out.chars().take(1200).collect()
    };
    type Text<'a> = &'a (dyn Fn(usize, usize, usize) -> String + Sync);
    let kinds: [(&str, Text); 2] = [
        ("dictionary words", &dictionary),
        ("words that never repeat", &unique),
    ];
    for (kind, text) in kinds {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        std::fs::create_dir_all(&project).unwrap();
        let sessions = SessionStore {
            dir: dir.path().join("sessions"),
        };
        for c in 0..500 {
            let s = saved(&format!("ses_{c:04}"), &project, 20, &|t, side| {
                text(c, t, side)
            });
            sessions.save(&s).unwrap();
        }
        let mut sizes = Vec::new();
        for long_chats in [0u32, 200] {
            let store_dir = dir.path().join(format!("store-{long_chats}"));
            let store: Arc<dyn Store> =
                Arc::new(SqliteStore::open(&store_dir, &project, 1).unwrap());
            let mut config = hae_config::KnowledgeConfig::default();
            config.chats.long_chats = long_chats;
            let started = std::time::Instant::now();
            let core = core_on(dir.path(), store.clone(), config).with_clock(Arc::new(|| 0));
            core.build(None);
            core.settled().await;
            let secs = started.elapsed().as_secs_f64();
            drop(core);
            drop(store);
            let bytes: u64 = std::fs::read_dir(&store_dir)
                .unwrap()
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().starts_with("core.sqlite"))
                .map(|e| e.metadata().unwrap().len())
                .sum();
            println!(
                "{kind}: long_chats {long_chats}: {:.1} MiB, {secs:.1} s ({:.0} chats/s)",
                bytes as f64 / MIB,
                500.0 / secs
            );
            sizes.push(bytes);
        }
        let grown = sizes[1].saturating_sub(sizes[0]) as f64 / MIB;
        let chars = 200.0 * (48_000.0 - 20.0 * 600.0);
        println!(
            "{kind}: the long form adds {grown:.1} MiB ({:.2} bytes per added character)",
            grown * MIB / chars
        );
        assert!(grown < 32.0, "{kind}: {grown:.1} MiB");
    }
}

// --- A live MCP call (the stdio fixture of `hae-mcp`) ---------------------------------------------

/// A scripted chat calls the fixture server's `echo`: the call `ran → mcp:fx` (the configured
/// name, found from the tool's name at the call site) and nothing of its arguments is stored.
#[cfg(unix)]
#[tokio::test]
async fn a_live_mcp_call_names_its_server_and_keeps_no_argument() {
    let exe = std::env::current_exe().unwrap();
    let fixture = exe
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("examples/fixture_server");
    assert!(
        fixture.exists(),
        "build the MCP fixture first (cargo test --workspace builds it): {}",
        fixture.display()
    );
    let dir = tempfile::tempdir().unwrap();
    let script = vec![
        calls(&[(
            "m1",
            "fx_echo",
            &json!({"text": "planted-mcp-argument"}).to_string(),
        )]),
        text("echoed"),
    ];
    let provider = ScriptedProvider::new(script);
    let store = Arc::new(MemStore::new());
    let config =
        json!({"mcp": {"fx": {"type": "local", "command": [fixture.display().to_string()]}}});
    let mut deps = deps(dir.path(), provider.clone(), fake_tools(), config);
    deps.start_mcp = true;
    deps.knowledge = Some(store.clone());
    let mut handle = hae_core::spawn_with_mode(deps, PermissionMode::Yolo, true);
    let sid = match recv(&mut handle).await {
        hae_protocol::AgentEvent::SessionStarted { session_id, .. } => session_id,
        other => panic!("{other:?}"),
    };
    let mut h = Harness {
        handle,
        provider,
        dir,
        session_id: sid.clone(),
    };
    // `/mcp` answers once the servers settled: the tool is there for the turn.
    h.send(hae_protocol::Op::Command {
        name: "mcp".into(),
        args: String::new(),
    })
    .await;
    loop {
        if let hae_protocol::AgentEvent::CommandReply { text, .. } = recv(&mut h.handle).await {
            assert!(text.contains("fx (local): connected"), "{text}");
            break;
        }
    }
    h.turn("echo something").await;
    let key = format!("call:{sid}/1/1");
    until("the server edge", || {
        live_edges(&store, &key)
            .iter()
            .any(|(e, n)| e.relation == Relation::Ran && n.key == "mcp:fx")
    })
    .await;
    let journal = std::fs::read_to_string(h.dir.path().join(format!("chats/{sid}.jsonl"))).unwrap();
    assert!(
        journal.contains(r#""t":"used","turn":1,"seq":1,"server":"fx""#),
        "{journal}"
    );
    assert!(!journal.contains("planted-mcp-argument"));
    let call = store.node(&key).unwrap().unwrap();
    assert!(
        !call.text.contains("planted") && !call.label.contains("planted"),
        "{call:?}"
    );
    let _ = h.shutdown().await;
}

/// T70-001's sibling: a subagent called as `Task` is still the chat's child in its journal.
#[tokio::test]
async fn a_task_call_in_another_case_is_still_a_child() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(MemStore::new());
    let (events, _rx) = tokio::sync::mpsc::channel(64);
    let core = KnowledgeCore::new(store, options(dir.path()), events, None);
    let s = session("ses_t", dir.path());
    let metadata = json!({"session_id": "ses_kid", "agent": "explore"});
    let args = json!({"description": "map it"});
    core.turn_started(&s, Some(1), "go");
    core.call_with(
        &call(1, 1, "Task", &[], None),
        "ses_t",
        CallFacts {
            metadata: &metadata,
            args: &args,
            server: None,
        },
    );
    core.turn_finished("completed", "done", false);
    core.settled().await;
    let journal = hae_knowledge::journal::read(&dir.path().join("chats/ses_t.jsonl"));
    assert!(
        journal
            .iter()
            .any(|l| matches!(l, Line::Child { session, .. } if session == "ses_kid")),
        "{journal:?}"
    );
}
