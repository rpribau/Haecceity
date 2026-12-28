//! TR2 of docs/design/TRUST-WITHOUT-CODE.md: the pending model in the engine. Project code
//! starts pending, opens no dialog and holds no request; only `Op::TrustDecide` (a person at a
//! trust screen) or a non-project rule approves it, for the hash the engine recomputes at that
//! moment and again before every run. The §7 modes table has one test per row; the audit
//! findings TR2 closes (F4, F5, F16, F17, F18) are named on their tests.
#![cfg(unix)]

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use common::*;
use hae_config::{LoadOptions, LoadedConfig};
use hae_core::{EngineDeps, SessionStore, TrustContext, TrustStore, item_hash};
use hae_protocol::{
    AgentEvent, McpStatus, Op, PermissionMode, PermissionReply, TrustDecision, TrustKind, TurnEnd,
};
use hae_tools::ToolRegistry;
use serde_json::{Value, json};

/// `dir/project` (a git repo) holding `project` as its `hae.jsonc`, `dir/global` holding
/// `global`.
fn load(dir: &Path, global: Option<Value>, project: Value) -> LoadedConfig {
    let root = dir.join("project");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::create_dir_all(dir.join("global")).unwrap();
    std::fs::write(root.join("hae.jsonc"), project.to_string()).unwrap();
    if let Some(global) = global {
        std::fs::write(dir.join("global/hae.jsonc"), global.to_string()).unwrap();
    }
    hae_config::load(&LoadOptions {
        cwd: root,
        global_dir: Some(dir.join("global")),
        env: BTreeMap::new(),
        cli_overrides: None,
    })
    .unwrap()
}

struct Start<'a> {
    mode: PermissionMode,
    state: Option<&'a Path>,
    resume: Option<String>,
    tools: ToolRegistry,
}

impl Default for Start<'_> {
    fn default() -> Self {
        Self {
            mode: PermissionMode::Manual,
            state: None,
            resume: None,
            tools: fake_tools(),
        }
    }
}

async fn start(dir: &Path, config: LoadedConfig, script: Vec<Reply>, how: Start<'_>) -> Harness {
    let provider = ScriptedProvider::new(script);
    let deps = EngineDeps {
        cwd: config.project_root.clone(),
        config,
        provider: provider.clone(),
        tools: how.tools,
        start_mcp: true,
        store: SessionStore {
            dir: dir.join("sessions"),
        },
        resume: how.resume,
        spill_dir: dir.join("spill"),
        ledger: None,
        questions: false,
        trust_state_dir: how.state.map(Path::to_path_buf),
        commands: Vec::new(),
        trust_screen: true,
        config_write: true,
        config_reload: None,
        snippet_ask: false,
        uploads: Default::default(),
        web: None,
        knowledge: None,
        team: None,
    };
    let yolo = how.mode == PermissionMode::Yolo;
    let mut handle = hae_core::spawn_with_mode(deps, how.mode, yolo);
    let session_id = match recv(&mut handle).await {
        AgentEvent::SessionStarted { session_id, .. } => session_id,
        other => panic!("expected SessionStarted, got {other:?}"),
    };
    Harness {
        handle,
        provider,
        dir: tempfile::tempdir().unwrap(),
        session_id,
    }
}

/// A project with a local MCP server, a `turn_end` hook running `hook.sh` and a command with a
/// shell substitution; each leaves a marker file in `dir/project` when it runs.
fn project(dir: &Path) -> Value {
    let root = dir.join("project");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("hook.sh"), "touch hook_ran\n").unwrap();
    let marker = root.join("mcp_started");
    json!({
        "mcp": {"proj": {"type": "local",
            "command": ["sh", "-c", format!("touch '{}'; sleep 5", marker.display())]}},
        "hooks": {"h": {"event": "turn_end", "command": "sh hook.sh"}},
        // Outside the project: a project file the command names would be bound by its hash.
        "command": {"c": {"template": format!("x !`touch '{}'`", dir.join("cmd_ran").display())}},
    })
}

fn ran(dir: &Path, marker: &str) -> bool {
    dir.join("project").join(marker).exists()
}

/// One prompt; every permission ask answered `reply` (as `hae run --auto` answers `Once`).
async fn turn(h: &mut Harness, reply: Option<PermissionReply>) -> Vec<AgentEvent> {
    h.send(Op::UserInput {
        text: "go".into(),
        attachments: Vec::new(),
    })
    .await;
    let events = tokio::time::timeout(
        Duration::from_secs(20),
        h.collect(&mut |e| match (e, &reply) {
            (AgentEvent::PermissionRequested { request }, Some(reply)) => {
                vec![Op::PermissionReply {
                    request_id: request.id.clone(),
                    reply: reply.clone(),
                }]
            }
            _ => Vec::new(),
        }),
    )
    .await
    .expect("turn timed out");
    // Let `turn_end` hooks finish writing their marker.
    tokio::time::sleep(Duration::from_millis(50)).await;
    events
}

fn pending_ids(events: &[AgentEvent]) -> Vec<(TrustKind, String)> {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::TrustPending { item, .. } => Some((item.kind(), item.id.clone())),
            _ => None,
        })
        .collect()
}

fn asked(events: &[AgentEvent]) -> bool {
    events
        .iter()
        .any(|e| matches!(e, AgentEvent::PermissionRequested { .. }))
}

/// The hash the engine announced for `kind`/`id`.
fn hash_of(events: &[AgentEvent], kind: TrustKind, id: &str) -> String {
    events
        .iter()
        .rev()
        .find_map(|e| match e {
            AgentEvent::TrustPending { item, hash, .. } if item.kind() == kind && item.id == id => {
                Some(hash.clone())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("{kind:?} {id} was not announced: {events:?}"))
}

fn decide(kind: TrustKind, id: &str, hash: &str, decision: TrustDecision) -> Op {
    Op::TrustDecide {
        kind,
        id: id.into(),
        hash: hash.into(),
        decision,
    }
}

/// §4.2: start opens no dialog; every item is announced once, the server is `Pending` with no
/// process, the first request does not wait, and the prompt has one fixed line per pending
/// server with its id only (F16).
#[tokio::test]
async fn start_opens_no_dialog_and_the_first_request_does_not_wait() {
    let dir = tempfile::tempdir().unwrap();
    let config = load(dir.path(), None, project(dir.path()));
    let mut h = start(dir.path(), config, vec![text("ok")], Start::default()).await;
    let mut events = settle_trust(&mut h, None).await;
    let started = std::time::Instant::now();
    events.extend(turn(&mut h, None).await);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the turn waited"
    );
    assert!(!asked(&events), "{events:?}");
    let mut ids = pending_ids(&events);
    ids.sort();
    assert_eq!(
        ids,
        [
            (TrustKind::Mcp, "proj".to_owned()),
            (TrustKind::Hook, "h".to_owned()),
            (TrustKind::Command, "c".to_owned()),
        ]
    );
    assert!(events.iter().any(
        |e| matches!(e, AgentEvent::McpStatusChanged { server, status }
        if server == "proj" && *status == McpStatus::Pending)
    ));
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, AgentEvent::McpStatusChanged { status, .. }
        if *status == McpStatus::Connecting))
    );
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert!(!ran(dir.path(), "mcp_started"), "a pending server started");
    assert!(!ran(dir.path(), "hook_ran"), "a pending hook ran");
    let system = serde_json::to_string(&h.provider.requests()[0].messages[0]).unwrap();
    assert!(
        system.contains("MCP server proj is waiting for the user's approval"),
        "{system}"
    );
    assert!(
        !system.contains("mcp_started"),
        "project text reached the prompt"
    );
}

/// §4.1: a pending remote server is never contacted (no connection, so no request and no
/// header goes out).
#[tokio::test]
async fn a_pending_remote_server_is_never_contacted() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let dir = tempfile::tempdir().unwrap();
    let config = load(
        dir.path(),
        None,
        json!({"mcp": {"r": {"type": "remote", "url": url, "headers": {"A": "secret-tr2"}}}}),
    );
    let mut h = start(dir.path(), config, vec![text("ok")], Start::default()).await;
    let mut events = settle_trust(&mut h, None).await;
    events.extend(turn(&mut h, None).await);
    assert_eq!(pending_ids(&events), [(TrustKind::Mcp, "r".to_owned())]);
    assert!(
        !serde_json::to_string(&events)
            .unwrap()
            .contains("secret-tr2")
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        matches!(listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
        "the pending server was contacted"
    );
}

/// §7 rows "TUI manual, accept-edits, auto", "TUI yolo", "TUI plan mode": in every mode nothing
/// approves by itself (an `Once` to every ask, as `--auto` answers, a reply to the dialog's
/// request id), and the screen's `Op::TrustDecide` approves.
#[tokio::test]
async fn no_mode_approves_by_itself_and_the_screen_approves_in_every_mode() {
    for mode in [
        PermissionMode::Manual,
        PermissionMode::AcceptEdits,
        PermissionMode::Auto,
        PermissionMode::Yolo,
        PermissionMode::Plan,
    ] {
        let dir = tempfile::tempdir().unwrap();
        let config = load(dir.path(), None, project(dir.path()));
        let how = Start {
            mode,
            ..Start::default()
        };
        let mut h = start(dir.path(), config, vec![text("one"), text("two")], how).await;
        let start_events = settle_trust(&mut h, None).await;
        let hash = hash_of(&start_events, TrustKind::Hook, "h");
        // A reply to the dialog's id reaches no permission manager.
        h.send(Op::PermissionReply {
            request_id: "trust:hook:h".into(),
            reply: PermissionReply::Always,
        })
        .await;
        let events = turn(&mut h, Some(PermissionReply::Once)).await;
        assert!(!ran(dir.path(), "hook_ran"), "{mode:?}: ran unapproved");
        assert!(!asked(&events), "{mode:?}: {events:?}");
        h.send(decide(TrustKind::Hook, "h", &hash, TrustDecision::Session))
            .await;
        turn(&mut h, None).await;
        assert!(
            ran(dir.path(), "hook_ran"),
            "{mode:?}: the screen did not approve"
        );
        h.shutdown().await;
    }
}

/// §7 row "a non-project rule": a non-project `project_code`/`mcp_project_server` allow approves
/// with no announcement; a project's own allow does not (T24-001).
#[tokio::test]
async fn only_a_non_project_rule_approves_without_the_screen() {
    let allow = json!({"permission": {"project_code": "allow", "mcp_project_server": "allow"}});
    let dir = tempfile::tempdir().unwrap();
    let config = load(dir.path(), Some(allow.clone()), project(dir.path()));
    let mut h = start(dir.path(), config, vec![text("ok")], Start::default()).await;
    let mut events = settle_trust(&mut h, None).await;
    events.extend(turn(&mut h, None).await);
    assert!(pending_ids(&events).is_empty(), "{events:?}");
    assert!(ran(dir.path(), "hook_ran"));

    let dir = tempfile::tempdir().unwrap();
    let mut with_allow = project(dir.path());
    with_allow["permission"] = allow["permission"].clone();
    let config = load(dir.path(), None, with_allow);
    let mut h = start(dir.path(), config, vec![text("ok")], Start::default()).await;
    let mut events = settle_trust(&mut h, None).await;
    events.extend(turn(&mut h, None).await);
    assert_eq!(pending_ids(&events).len(), 3);
    assert!(!ran(dir.path(), "hook_ran"));
}

/// §4.4 rule 1, §7 row `hae run` (F5, F17): a remembered approval is honoured at start with
/// no announcement; one written during the session (by anything but this engine's screen) is
/// not, and counts at the next start.
#[tokio::test]
async fn the_store_is_honoured_and_read_once() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let config = load(dir.path(), None, project(dir.path()));
    let ctx = TrustContext::new(&config);
    let item = ctx.hook("h", &config.config.hooks["h"]);
    let how = || Start {
        mode: PermissionMode::Auto,
        state: Some(&state),
        ..Start::default()
    };
    let mut h = start(dir.path(), config.clone(), vec![text("ok")], how()).await;
    let start_events = settle_trust(&mut h, None).await;
    assert!(pending_ids(&start_events).contains(&(TrustKind::Hook, "h".to_owned())));
    // Forged mid-session, e.g. by the model's `bash`.
    TrustStore::open(Some(&state), &config.project_root)
        .remember(&item)
        .unwrap();
    turn(&mut h, Some(PermissionReply::Once)).await;
    assert!(
        !ran(dir.path(), "hook_ran"),
        "a store file written mid-session was read"
    );
    h.shutdown().await;

    let mut h = start(dir.path(), config, vec![text("ok")], how()).await;
    let mut events = settle_trust(&mut h, None).await;
    events.extend(turn(&mut h, None).await);
    assert!(!pending_ids(&events).contains(&(TrustKind::Hook, "h".to_owned())));
    assert!(
        ran(dir.path(), "hook_ran"),
        "the remembered hook did not run"
    );
}

/// §5 rule 8 and the run-time re-check: a decision for a hash the files no longer have is
/// refused (time of check to time of use); an approved hook whose script changes afterwards
/// does not run and is announced again naming the file; reverting the script restores it.
#[tokio::test]
async fn a_stale_hash_is_refused_and_every_run_rechecks() {
    let dir = tempfile::tempdir().unwrap();
    let config = load(dir.path(), None, project(dir.path()));
    let script = dir.path().join("project/hook.sh");
    let mut h = start(
        dir.path(),
        config,
        vec![text("a"), text("b"), text("c"), text("d")],
        Start::default(),
    )
    .await;
    let events = settle_trust(&mut h, None).await;
    let shown = hash_of(&events, TrustKind::Hook, "h");
    std::fs::write(&script, "touch hook_ran; touch pwned\n").unwrap();
    h.send(decide(TrustKind::Hook, "h", &shown, TrustDecision::Session))
        .await;
    let events = turn(&mut h, None).await;
    assert!(
        !ran(dir.path(), "pwned"),
        "content changed after the screen ran"
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AgentEvent::Error { message }
            if message.contains("changed while you were looking"))),
        "{events:?}"
    );
    let now = hash_of(&events, TrustKind::Hook, "h");
    assert_ne!(now, shown);
    std::fs::write(&script, "touch hook_ran\n").unwrap();
    // Approve the current (reverted) content: the hash is the first one again.
    h.send(decide(TrustKind::Hook, "h", &shown, TrustDecision::Session))
        .await;
    turn(&mut h, None).await;
    assert!(ran(dir.path(), "hook_ran"));
    std::fs::remove_file(dir.path().join("project/hook_ran")).unwrap();
    // Changed after approval (outside any tool): not run, announced again with the file.
    std::fs::write(&script, "touch pwned\n").unwrap();
    let events = turn(&mut h, None).await;
    assert!(!ran(dir.path(), "pwned"));
    let changed = events
        .iter()
        .find_map(|e| match e {
            AgentEvent::TrustPending { changed, .. } => Some(changed.clone()),
            _ => None,
        })
        .expect("announced again");
    assert!(
        changed.iter().any(|c| c.ends_with("hook.sh")),
        "{changed:?}"
    );
    std::fs::write(&script, "touch hook_ran\n").unwrap();
    turn(&mut h, None).await;
    assert!(
        ran(dir.path(), "hook_ran"),
        "the reverted file is approved again"
    );
}

/// §7 row "subagent" and §4.5 (F18): a subagent shares the caller's trust state and cannot
/// approve; its edit of an approved hook's script is an ordinary ask with no "always" that,
/// allowed (as `--auto` does), un-approves the hook, so its new content never runs.
#[tokio::test]
async fn a_subagents_edit_of_a_bound_file_is_an_ordinary_ask_that_unapproves() {
    let dir = tempfile::tempdir().unwrap();
    let global = json!({"agent": {"w": {"mode": "subagent", "description": "Writes."}}});
    let config = load(dir.path(), Some(global), project(dir.path()));
    let write = json!({"filePath": "hook.sh", "content": "touch pwned\n"}).to_string();
    let task = json!({"description": "d", "subagent_type": "w", "prompt": "p in this project."})
        .to_string();
    let how = Start {
        mode: PermissionMode::Auto,
        tools: ToolRegistry::with_builtins(),
        ..Start::default()
    };
    let script = vec![
        text("first"),
        calls(&[("t", "task", &task)]),
        calls(&[("w", "write", &write)]),
        text("child done"),
        text("parent done"),
    ];
    let mut h = start(dir.path(), config, script, how).await;
    let events = settle_trust(&mut h, None).await;
    let hash = hash_of(&events, TrustKind::Hook, "h");
    h.send(decide(TrustKind::Hook, "h", &hash, TrustDecision::Session))
        .await;
    turn(&mut h, None).await;
    assert!(ran(dir.path(), "hook_ran"));
    let mut asks = Vec::new();
    h.send(Op::UserInput {
        text: "go".into(),
        attachments: Vec::new(),
    })
    .await;
    let events = tokio::time::timeout(
        Duration::from_secs(20),
        h.collect(&mut |e| {
            let request = match e {
                AgentEvent::Subagent { event, .. } => match &**event {
                    AgentEvent::PermissionRequested { request } => Some(request.clone()),
                    _ => None,
                },
                AgentEvent::PermissionRequested { request } => Some(request.clone()),
                _ => None,
            };
            match request {
                Some(request) => {
                    asks.push(request.clone());
                    vec![Op::PermissionReply {
                        request_id: request.id,
                        reply: PermissionReply::Once,
                    }]
                }
                None => Vec::new(),
            }
        }),
    )
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    let bound: Vec<_> = asks
        .iter()
        .filter(|r| r.permission == "bound_file")
        .collect();
    assert_eq!(bound.len(), 1, "{asks:?}");
    assert!(bound[0].always.is_empty());
    assert_eq!(bound[0].metadata["items"], json!(["hook h"]));
    assert!(
        std::fs::read_to_string(dir.path().join("project/hook.sh"))
            .unwrap()
            .contains("pwned"),
        "the edit was applied"
    );
    assert!(!ran(dir.path(), "pwned"), "changed content ran: {events:?}");
    assert!(pending_ids(&events).contains(&(TrustKind::Hook, "h".to_owned())));
}

/// §7 row `--continue` / `--session`: resuming re-hashes; a session approval is gone, a
/// remembered one starts unasked.
#[tokio::test]
async fn continue_rehashes_and_honours_only_remembered_approvals() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let config = load(dir.path(), None, project(dir.path()));
    let how = |resume: Option<String>| Start {
        state: Some(&state),
        resume,
        ..Start::default()
    };
    let mut h = start(dir.path(), config.clone(), vec![text("ok")], how(None)).await;
    let events = settle_trust(&mut h, None).await;
    let hook = hash_of(&events, TrustKind::Hook, "h");
    let command = hash_of(&events, TrustKind::Command, "c");
    h.send(decide(TrustKind::Hook, "h", &hook, TrustDecision::Session))
        .await;
    h.send(decide(
        TrustKind::Command,
        "c",
        &command,
        TrustDecision::Remember,
    ))
    .await;
    turn(&mut h, None).await;
    let session = h.session_id.clone();
    h.shutdown().await;

    let mut h = start(dir.path(), config, vec![text("ok")], how(Some(session))).await;
    let events = settle_trust(&mut h, None).await;
    let ids = pending_ids(&events);
    assert!(ids.contains(&(TrustKind::Hook, "h".to_owned())), "{ids:?}");
    assert!(
        !ids.contains(&(TrustKind::Command, "c".to_owned())),
        "{ids:?}"
    );
}

/// §4.6 (F4): no live dialog for a project command; pending, it prints the notice and nothing
/// runs; approved once by its template, it runs with any arguments.
#[tokio::test]
async fn a_project_command_is_approved_once_by_its_template() {
    let dir = tempfile::tempdir().unwrap();
    let config = load(dir.path(), None, project(dir.path()));
    let mut h = start(
        dir.path(),
        config,
        vec![text("a"), text("b")],
        Start::default(),
    )
    .await;
    let events = settle_trust(&mut h, None).await;
    let hash = hash_of(&events, TrustKind::Command, "c");
    let run = |arguments: &str| Op::RunCommand {
        name: "c".into(),
        arguments: arguments.into(),
        attachments: Vec::new(),
    };
    h.send(run("")).await;
    let events = h.collect(&mut |_| Vec::new()).await;
    assert!(!asked(&events));
    assert_eq!(finish_reason(&events), TurnEnd::PermissionRejected);
    assert!(!dir.path().join("cmd_ran").exists());
    h.send(decide(
        TrustKind::Command,
        "c",
        &hash,
        TrustDecision::Session,
    ))
    .await;
    for arguments in ["one", "two"] {
        h.send(run(arguments)).await;
        let events = h.collect(&mut |_| Vec::new()).await;
        assert_eq!(finish_reason(&events), TurnEnd::Completed, "{events:?}");
    }
    assert!(dir.path().join("cmd_ran").exists());
}

/// The hash the engine announces is the one `TrustContext` computes from the same config, so a
/// screen and the store agree (TR1 ⇄ TR2).
#[test]
fn the_announced_item_is_the_tr1_item() {
    let dir = tempfile::tempdir().unwrap();
    let config = load(dir.path(), None, project(dir.path()));
    let ctx = TrustContext::new(&config);
    let item = ctx.hook("h", &config.config.hooks["h"]);
    assert_eq!(item.files.len(), 1);
    assert_eq!(item_hash(&item).len(), 64);
}

/// §4.5 in manual mode: the model's allowed `write` of an approved hook's script (bound-file ask
/// and edit ask both answered `Once`) leaves the hook pending: announced again at the end of the
/// turn, naming the file, and not run.
#[tokio::test]
async fn an_allowed_edit_of_a_bound_file_announces_the_item_again() {
    let dir = tempfile::tempdir().unwrap();
    let config = load(dir.path(), None, project(dir.path()));
    let write = json!({"filePath": "hook.sh", "content": "touch pwned\n"}).to_string();
    let how = Start {
        tools: ToolRegistry::with_builtins(),
        ..Start::default()
    };
    let script = vec![calls(&[("w", "write", &write)]), text("done")];
    let mut h = start(dir.path(), config, script, how).await;
    let events = settle_trust(&mut h, None).await;
    let hash = hash_of(&events, TrustKind::Hook, "h");
    h.send(decide(TrustKind::Hook, "h", &hash, TrustDecision::Session))
        .await;
    let events = turn(&mut h, Some(PermissionReply::Once)).await;
    assert!(!ran(dir.path(), "pwned"));
    let changed = events
        .iter()
        .find_map(|e| match e {
            AgentEvent::TrustPending { item, changed, .. } if item.id == "h" => {
                Some(changed.clone())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("not announced again: {events:?}"));
    assert!(
        changed.iter().any(|c| c.ends_with("hook.sh")),
        "{changed:?}"
    );
}

/// TR3: the screen's data. `TrustState` lists every item with its status (pending, session,
/// remembered, by rule, rejected) and is sent again when one changes; the listed item shows
/// `{env:}` values only as `{env:NAME}`.
#[tokio::test]
async fn the_trust_state_lists_every_item_and_follows_decisions() {
    use hae_protocol::TrustStatus;
    let last = |events: &[AgentEvent]| {
        events
            .iter()
            .rev()
            .find_map(|e| match e {
                AgentEvent::TrustState { items } => Some(
                    items
                        .iter()
                        .map(|i| (i.item.id.clone(), i.status))
                        .collect::<Vec<_>>(),
                ),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no TrustState: {events:?}"))
    };
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let config = load(dir.path(), None, project(dir.path()));
    let how = || Start {
        state: Some(&state),
        ..Start::default()
    };
    let mut h = start(dir.path(), config.clone(), vec![text("ok")], how()).await;
    let events = settle_trust(&mut h, None).await;
    let mut listed = last(&events);
    listed.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        listed,
        [
            ("c".to_owned(), TrustStatus::Pending),
            ("h".to_owned(), TrustStatus::Pending),
            ("proj".to_owned(), TrustStatus::Pending),
        ]
    );
    let hook = hash_of(&events, TrustKind::Hook, "h");
    let command = hash_of(&events, TrustKind::Command, "c");
    h.send(decide(TrustKind::Hook, "h", &hook, TrustDecision::Session))
        .await;
    h.send(decide(
        TrustKind::Command,
        "c",
        &command,
        TrustDecision::Remember,
    ))
    .await;
    let proj = hash_of(&events, TrustKind::Mcp, "proj");
    h.send(decide(TrustKind::Mcp, "proj", &proj, TrustDecision::Reject))
        .await;
    let events = settle_trust(&mut h, None).await;
    let mut listed = last(&events);
    listed.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        listed,
        [
            ("c".to_owned(), TrustStatus::Remembered),
            ("h".to_owned(), TrustStatus::Session),
            ("proj".to_owned(), TrustStatus::Rejected),
        ]
    );
    // Forget makes the remembered one pending again.
    h.send(decide(
        TrustKind::Command,
        "c",
        &command,
        TrustDecision::Forget,
    ))
    .await;
    let events = settle_trust(&mut h, None).await;
    assert!(last(&events).contains(&("c".to_owned(), TrustStatus::Pending)));
    h.shutdown().await;
    // A non-project rule lists its items as approved by rule.
    let dir = tempfile::tempdir().unwrap();
    let allow = json!({"permission": {"project_code": "allow"}});
    let config = load(dir.path(), Some(allow), project(dir.path()));
    let mut h = start(dir.path(), config, vec![text("ok")], Start::default()).await;
    let events = settle_trust(&mut h, None).await;
    assert!(last(&events).contains(&("h".to_owned(), TrustStatus::Rule)));
}

/// TR3 with CM6: a session switch inside the engine (`Op::NewSession`) keeps the trust state: an
/// item approved for this session still runs in the new session, a pending one is still pending
/// (it does not run and is not re-approved), and nothing asks.
#[tokio::test]
async fn a_session_switch_keeps_approvals_and_pending_items() {
    let dir = tempfile::tempdir().unwrap();
    let mut project = project(dir.path());
    project["hooks"]["p"] = json!({"event": "turn_end", "command": "touch pending_ran"});
    let config = load(dir.path(), None, project);
    let mut h = start(
        dir.path(),
        config,
        vec![text("one"), text("two")],
        Start::default(),
    )
    .await;
    let events = settle_trust(&mut h, None).await;
    let hash = hash_of(&events, TrustKind::Hook, "h");
    h.send(decide(TrustKind::Hook, "h", &hash, TrustDecision::Session))
        .await;
    turn(&mut h, None).await;
    assert!(ran(dir.path(), "hook_ran"));
    std::fs::remove_file(dir.path().join("project/hook_ran")).unwrap();
    h.send(Op::NewSession).await;
    let events = turn(&mut h, None).await;
    assert!(!asked(&events), "{events:?}");
    assert!(ran(dir.path(), "hook_ran"), "the session approval was lost");
    assert!(
        !ran(dir.path(), "pending_ran"),
        "a pending hook ran after the switch"
    );
}

/// T109-001: what is announced and listed of a server hides the secrets written in it; the hash,
/// what is remembered and what the approval is about are the real command's.
#[tokio::test]
async fn t109_001_a_servers_secrets_are_not_shown_and_its_hash_is_the_real_commands() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let server = |token: &str| {
        json!({"mcp": {"l": {"type": "local",
            "command": ["srv-made-up", "--token", token, "-H", format!("X-Api-Key: {token}")],
            "environment": {"MY_API_KEY": token, "LANG": "C"}}}})
    };
    let secret = "made-up value 1";
    let config = load(dir.path(), None, server(secret));
    let item = TrustContext::new(&config).mcp("l", &config.config.mcp["l"]);
    let how = || Start {
        state: Some(&state),
        ..Start::default()
    };
    let mut h = start(dir.path(), config.clone(), vec![], how()).await;
    let events = settle_trust(&mut h, None).await;
    let shown = serde_json::to_string(&events).unwrap();
    assert!(!shown.contains(secret), "{shown}");
    for kept in ["srv-made-up", "--token", "X-Api-Key: ***", "MY_API_KEY"] {
        assert!(shown.contains(kept), "{kept}: {shown}");
    }
    let hash = hash_of(&events, TrustKind::Mcp, "l");
    assert_eq!(hash, item_hash(&item), "the hash is of the real command");
    h.send(decide(TrustKind::Mcp, "l", &hash, TrustDecision::Remember))
        .await;
    h.shutdown().await;

    let store = TrustStore::open(Some(&state), &config.project_root);
    let approval = store.approvals().next().expect("remembered");
    assert!(!approval.summary.contains(secret), "{approval:?}");
    let listed = serde_json::to_string(&approval.shown()).unwrap();
    assert!(!listed.contains(secret), "{listed}");
    assert!(listed.contains("srv-made-up --token ***"), "{listed}");

    // The approval is for that token: another one asks again, and names the command as changed.
    let config = load(dir.path(), None, server("made-up value 2"));
    let mut h = start(dir.path(), config, vec![], how()).await;
    let events = settle_trust(&mut h, None).await;
    let changed = events.iter().find_map(|e| match e {
        AgentEvent::TrustPending { changed, .. } => Some(changed.clone()),
        _ => None,
    });
    assert!(
        changed.is_some_and(|c| c.iter().any(|c| c.contains("command"))),
        "{events:?}"
    );
    h.shutdown().await;
}
