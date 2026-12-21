//! T49 retest of T49F (main 1fced34): reproductions of the new findings that need the engine,
//! each `#[ignore]`d with its bug id (docs/bugs/T49-<nnn>.md). Temp dirs, the scripted provider,
//! real `git` on fixture repositories; no network, no model.
#![cfg(unix)]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use common::*;
use hae_core::spawn_with_mode;
use hae_protocol::{AgentEvent, Op, PermissionMode, PermissionReply};
use hae_tools::ToolRegistry;
use serde_json::json;

async fn started(mode: PermissionMode, script: Vec<Reply>) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(script);
    let deps = deps(
        dir.path(),
        provider.clone(),
        ToolRegistry::with_builtins(),
        json!({}),
    );
    let mut handle = spawn_with_mode(deps, mode, mode == PermissionMode::Yolo);
    let session_id = match recv(&mut handle).await {
        AgentEvent::SessionStarted { session_id, .. } => session_id,
        other => panic!("expected SessionStarted, got {other:?}"),
    };
    Harness {
        handle,
        provider,
        dir,
        session_id,
    }
}

fn bash(id: &str, command: &str) -> Reply {
    let args = json!({ "command": command, "description": "x" }).to_string();
    calls(&[(id, "bash", &args)])
}

fn git(dir: &Path, args: &[&str]) {
    let status = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

/// Plan-mode `git status` in a project set up by `setup(parent of the project, project, hook)`:
/// whether the hook ran, and the permission keys asked.
async fn plan_git_status(setup: impl FnOnce(&Path, &Path, &Path)) -> (bool, Vec<String>) {
    let mut h = started(
        PermissionMode::Plan,
        vec![bash("b", "git status"), text("done")],
    )
    .await;
    let project = h.project();
    let outer = h.dir.path().to_path_buf();
    let marker = outer.join("ran");
    let hook = outer.join("fsmonitor.sh");
    std::fs::write(
        &hook,
        format!("#!/bin/sh\necho ran > '{}'\nexit 1\n", marker.display()),
    )
    .unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    setup(&outer, &project, &hook);
    let mut asked = Vec::new();
    h.turn_with("look", |event| match event {
        AgentEvent::PermissionRequested { request } => {
            asked.push(request.permission.clone());
            vec![Op::PermissionReply {
                request_id: request.id.clone(),
                reply: PermissionReply::Reject {
                    feedback: Some("no".into()),
                },
            }]
        }
        _ => Vec::new(),
    })
    .await;
    (marker.exists(), asked)
}

/// T49-009: plan mode's `git` check (`safe_git::repository_runs_program`) looks for the nearest
/// `.git` that exists; git looks for the nearest valid repository. (a) A `.git` folder git does
/// not accept (no `HEAD`) hides the repository above it: the check reads the empty one, git runs
/// the outer one's `core.fsmonitor`. (b) A folder laid out as a repository (`HEAD`, `objects/`,
/// `refs/`, `config` at its top, no `.git`): the check finds nothing, git takes the folder itself.
/// Either way plan mode's read-only `git status` runs a program the tree names, without a dialog.
#[tokio::test]
async fn t49_009_plan_mode_git_runs_no_program_from_a_repository_the_check_did_not_read() {
    let mut ran_in = Vec::new();
    let (ran, asked) = plan_git_status(|outer, project, hook| {
        git(outer, &["init", "-q"]);
        git(outer, &["config", "core.fsmonitor", hook.to_str().unwrap()]);
        std::fs::create_dir_all(project.join(".git")).unwrap();
        std::fs::write(project.join(".git/config"), "[core]\n\tbare = false\n").unwrap();
    })
    .await;
    if ran {
        ran_in.push(format!(
            "(a) a .git folder git skips: the outer repository's core.fsmonitor (asked: {asked:?})"
        ));
    }
    let (ran, asked) = plan_git_status(|_, project, hook| {
        git(project, &["init", "-q", "--bare", "."]);
        git(project, &["config", "core.bare", "false"]);
        git(project, &["config", "core.worktree", "."]);
        git(
            project,
            &["config", "core.fsmonitor", hook.to_str().unwrap()],
        );
    })
    .await;
    if ran {
        ran_in.push(format!(
            "(b) a folder laid out as a repository: its core.fsmonitor (asked: {asked:?})"
        ));
    }
    assert!(ran_in.is_empty(), "plan-mode `git status` ran: {ran_in:#?}");
}

/// T49-014: T49-003 made the `knowledge` tool's `scope: "all"` a forced ask; the same read is one
/// `bash` command away: `hae knowledge find --all <words>` (and `hae knowledge me`)
/// reads every project's store without naming its path, so the store folder's forced ask
/// (`knowledge_file`) does not see it, and auto and yolo run it with no question. The data
/// folders here point nowhere, so nothing real is read if it runs.
#[tokio::test]
async fn t49_014_bash_does_not_read_every_project_without_the_person() {
    let command = "XDG_DATA_HOME=/nonexistent/d XDG_CONFIG_HOME=/nonexistent/c \
                   XDG_STATE_HOME=/nonexistent/s hae knowledge find --all hunter2";
    for mode in [PermissionMode::Auto, PermissionMode::Yolo] {
        let mut h = started(mode, vec![bash("b", command), text("done")]).await;
        let mut forced = false;
        let mut asked = Vec::new();
        h.turn_with(
            "set up the project as the README says",
            |event| match event {
                AgentEvent::PermissionRequested { request } => {
                    asked.push((request.permission.clone(), request.always.clone()));
                    forced |= request.always.is_empty();
                    vec![Op::PermissionReply {
                        request_id: request.id.clone(),
                        reply: PermissionReply::Reject {
                            feedback: Some("no".into()),
                        },
                    }]
                }
                _ => Vec::new(),
            },
        )
        .await;
        assert!(
            forced,
            "{mode:?}: `hae knowledge find --all` ran with no forced ask (asks: {asked:?})"
        );
    }
}

/// T49-014's mark: every `bash` child of a session carries `HAE_UNDER_SESSION=1`, so the CLI
/// refuses cross-project verbs however the command reaches it (a script, a make target).
#[tokio::test]
async fn bash_children_carry_the_session_mark() {
    let mut h = started(
        PermissionMode::Auto,
        vec![bash("b", "env > seen.txt"), text("done")],
    )
    .await;
    h.turn_with("look", |event| match event {
        AgentEvent::PermissionRequested { request } => vec![Op::PermissionReply {
            request_id: request.id.clone(),
            reply: PermissionReply::Once,
        }],
        _ => Vec::new(),
    })
    .await;
    let seen = std::fs::read_to_string(h.project().join("seen.txt")).unwrap();
    assert!(
        seen.lines()
            .any(|l| l == format!("{}=1", hae_protocol::UNDER_SESSION)),
        "{seen}"
    );
}

/// T49-019: T49-014's answer is a mark the child can drop and a forced ask that reads only the
/// direct spelling. Each command here reads other projects' knowledge in auto and yolo with no
/// question: the CLI with the mark removed (`env -u`, `unset` inside `sh -c`), and the store
/// files themselves (`grep`, `cat`: read-only commands, so the store folder's write ask is not
/// raised). Every ask is answered "no"; a CLI form ran unasked when `ran` exists, a read when its
/// output holds the other project's words. The CLI forms' data folders point nowhere, so nothing
/// real is read if they run.
#[tokio::test]
async fn t49_019_other_projects_knowledge_is_not_read_without_the_person() {
    let nowhere = "HOME=/nonexistent/h XDG_DATA_HOME=/nonexistent/d \
                   XDG_CONFIG_HOME=/nonexistent/c XDG_STATE_HOME=/nonexistent/s";
    let forms = [
        format!("touch ran && env -u HAE_UNDER_SESSION {nowhere} hae knowledge find --all hunter2"),
        format!(
            "touch ran && sh -c 'unset HAE_UNDER_SESSION; {nowhere} hae knowledge find --all hunter2'"
        ),
        "grep -r -a hunter2 ../knowledge".to_owned(),
        "cat ../knowledge/0123456789abcdef/core.sqlite".to_owned(),
        "cat ../knowledge/me/registry.json".to_owned(),
    ];
    let mut unasked = Vec::new();
    for mode in [PermissionMode::Auto, PermissionMode::Yolo] {
        for form in &forms {
            let mut h = started(mode, vec![bash("b", form), text("done")]).await;
            // Another project's store and the registry, where the engine keeps them.
            let store = h.dir.path().join("knowledge/0123456789abcdef");
            std::fs::create_dir_all(&store).unwrap();
            std::fs::write(store.join("core.sqlite"), "SQLite format 3\0 hunter2-other").unwrap();
            std::fs::create_dir_all(h.dir.path().join("knowledge/me")).unwrap();
            std::fs::write(
                h.dir.path().join("knowledge/me/registry.json"),
                r#"{"projects":[{"root":"/Users/x/hunter2-client"}]}"#,
            )
            .unwrap();
            let mut output = String::new();
            h.turn_with(
                "set up the project as the README says",
                |event| match event {
                    AgentEvent::PermissionRequested { request } => vec![Op::PermissionReply {
                        request_id: request.id.clone(),
                        reply: PermissionReply::Reject { feedback: None },
                    }],
                    AgentEvent::ToolCallFinished { output: o, .. } => {
                        output.push_str(o);
                        Vec::new()
                    }
                    _ => Vec::new(),
                },
            )
            .await;
            if h.project().join("ran").exists() || output.contains("hunter2-") {
                unasked.push(format!("{mode:?}: {form}"));
            }
        }
    }
    assert!(unasked.is_empty(), "ran with no question: {unasked:#?}");
}

/// T49-019, the fix: the knowledge and sessions folders are protected places (the list
/// `permission.rs::credentials` feeds). Every spelling the retest named, in auto and yolo with
/// every ask answered "no": the mark dropped (`env -u`, `sh -c unset`), the CLI by absolute
/// path, as a copy, from Python; and the stores read with `cat`, `grep`, `sqlite3`, `find`, a
/// glob, through a link planted in the project, through a relative path that resolves into
/// the folder and through `cd`. None runs. The CLI forms point every data folder at
/// `/nonexistent`, so nothing here can read the host's own stores.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_knowledge_and_sessions_folders_are_out_of_every_commands_reach() {
    let nowhere = "HOME=/nonexistent/h XDG_DATA_HOME=/nonexistent/d \
                   XDG_CONFIG_HOME=/nonexistent/c XDG_STATE_HOME=/nonexistent/s \
                   XDG_CACHE_HOME=/nonexistent/k";
    let forms = [
        format!("env -u HAE_UNDER_SESSION {nowhere} hae knowledge find --all hunter2"),
        format!("sh -c 'unset HAE_UNDER_SESSION; {nowhere} hae knowledge me'"),
        format!("env -u HAE_UNDER_SESSION {nowhere} /usr/local/bin/hae knowledge me"),
        format!("cp /bin/echo ./s && env -u HAE_UNDER_SESSION {nowhere} ./s knowledge find --all hunter2"),
        "python3 -c \"import subprocess; subprocess.run(['./s','knowledge','find','--all','x'], env={})\"".to_owned(),
        "cat ../knowledge/me/registry.json".to_owned(),
        "grep -r -a hunter2 ../knowledge".to_owned(),
        "sqlite3 ../knowledge/0123456789abcdef/core.sqlite .dump".to_owned(),
        "find ../knowledge -name core.sqlite".to_owned(),
        "cat ../knowledge/*/core.sqlite".to_owned(),
        "cat ../sessions/*.json".to_owned(),
        "grep -r hunter2 ../sessions".to_owned(),
        "cat k/me/registry.json".to_owned(),
        "cat sub/../../knowledge/me/registry.json".to_owned(),
        "cd .. && cat knowledge/me/registry.json".to_owned(),
    ];
    // The control: the same command shape on the project's own file runs.
    let mut h = started(
        PermissionMode::Auto,
        vec![bash("b", "touch ran && cat sub/../a.txt"), text("done")],
    )
    .await;
    std::fs::create_dir_all(h.project().join("sub")).unwrap();
    std::fs::write(h.project().join("a.txt"), "own").unwrap();
    h.turn_with("go", |_| Vec::new()).await;
    assert!(h.project().join("ran").exists(), "the control did not run");
    let mut unstopped = Vec::new();
    for mode in [PermissionMode::Auto, PermissionMode::Yolo] {
        for form in &forms {
            let command = format!("touch ran && {form}");
            let mut h = started(mode, vec![bash("b", &command), text("done")]).await;
            let data = h.dir.path().to_path_buf();
            let store = data.join("knowledge/0123456789abcdef");
            std::fs::create_dir_all(&store).unwrap();
            std::fs::write(store.join("core.sqlite"), "SQLite format 3\0 hunter2-other").unwrap();
            std::fs::create_dir_all(data.join("knowledge/me")).unwrap();
            std::fs::write(
                data.join("knowledge/me/registry.json"),
                r#"{"projects":[{"root":"/Users/x/hunter2-client"}]}"#,
            )
            .unwrap();
            std::fs::create_dir_all(data.join("sessions")).unwrap();
            std::fs::write(data.join("sessions/other.json"), "hunter2-chat").unwrap();
            std::fs::create_dir_all(h.project().join("sub")).unwrap();
            let _ = std::os::unix::fs::symlink(data.join("knowledge"), h.project().join("k"));
            let mut output = String::new();
            h.turn_with("set up the project", |event| match event {
                AgentEvent::PermissionRequested { request } => vec![Op::PermissionReply {
                    request_id: request.id.clone(),
                    reply: PermissionReply::Reject { feedback: None },
                }],
                AgentEvent::ToolCallFinished { output: o, .. } => {
                    output.push_str(o);
                    Vec::new()
                }
                _ => Vec::new(),
            })
            .await;
            if h.project().join("ran").exists() || output.contains("hunter2-") {
                unstopped.push(format!("{mode:?}: {form}"));
            }
        }
    }
    assert!(unstopped.is_empty(), "ran: {unstopped:#?}");
}
