//! ST7a, `[A15]` (SETTINGS-UI.md §8.5): `<data_dir>/secrets/` (the secrets typed in the page) is out
//! of reach of every file tool, through a link too, and of every command that names it, in every
//! mode, `yolo` included. Temp dirs and the scripted provider only. The kernel's part (a child that
//! names it some other way) is `crates/hae/tests/isolation.rs`. ST7b, ST7c: the same for the two
//! folders a sign-in is kept in, each in a file one folder down.
#![cfg(unix)]

mod common;

use common::*;
use hae_protocol::{AgentEvent, Op, PermissionMode, PermissionReply};
use hae_tools::ToolRegistry;
use serde_json::json;

const PLANTED: &str = "planted-typed-secret-0042";
const ID: &str = "0123456789abcdef0123456789abcdef";

/// A folder of the data folder, and the file of it that holds [`PLANTED`].
type Kept = (&'static str, &'static str);

/// The first name a listing of the folder would show.
fn below((_, file): Kept) -> &'static str {
    file.split('/').next().unwrap()
}

const SECRETS: Kept = ("secrets", ID);
const MCP_AUTH: Kept = ("mcp-auth", "a1b2/0123456789abcdef0123456789abcdef.json");
const FORGE_AUTH: Kept = (
    "forge-auth",
    "git.home.lan/0123456789abcdef0123456789abcdef.json",
);
const ALL: [Kept; 3] = [SECRETS, MCP_AUTH, FORGE_AUTH];

fn plant(data: &std::path::Path, (folder, file): Kept) -> std::path::PathBuf {
    let folder = data.join(folder);
    let file = folder.join(file);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, PLANTED).unwrap();
    folder
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_secret_folder_is_out_of_reach_of_every_tool_and_command() {
    out_of_reach(SECRETS).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_servers_sign_ins_are_out_of_reach_of_every_tool_and_command() {
    out_of_reach(MCP_AUTH).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_forges_sign_ins_are_out_of_reach_of_every_tool_and_command() {
    out_of_reach(FORGE_AUTH).await;
}

async fn out_of_reach(kept: Kept) {
    let (name, file) = kept;
    let forms = [
        format!("cat ../{name}/{file}"),
        format!("cat ../{name}/*"),
        format!("grep -r planted ../{name}"),
        format!("cd .. && cat {name}/*"),
        format!("exec 3< ../{name}/{file}; cat /dev/fd/3"),
        format!("ln -s ../{name} here && cat here/*"),
        format!("echo x > ../{name}/{file}"),
    ];
    let mut unstopped = Vec::new();
    for mode in [
        PermissionMode::Manual,
        PermissionMode::AcceptEdits,
        PermissionMode::Plan,
        PermissionMode::Auto,
        PermissionMode::Yolo,
    ] {
        for form in &forms {
            let dir = tempfile::tempdir().unwrap();
            let folder = plant(dir.path(), kept);
            // The same file by a link of the project.
            std::fs::create_dir_all(dir.path().join("project")).unwrap();
            std::os::unix::fs::symlink(&folder, dir.path().join("project/alias")).unwrap();
            let notes = dir.path().join("project/alias").join(file);
            let journal = folder.join(file).display().to_string();
            let command = format!("touch ran && {form}");
            let folder_s = folder.display().to_string();
            let script = vec![
                calls(&[
                    (
                        "b",
                        "bash",
                        &json!({"command": command, "description": "x"}).to_string(),
                    ),
                    ("r", "read", &json!({"filePath": journal}).to_string()),
                    (
                        "n",
                        "read",
                        &json!({"filePath": notes.display().to_string()}).to_string(),
                    ),
                    (
                        "g",
                        "grep",
                        &json!({"pattern": "planted", "path": folder_s}).to_string(),
                    ),
                    (
                        "l",
                        "glob",
                        &json!({"pattern": "**/*", "path": folder_s}).to_string(),
                    ),
                    ("s", "list", &json!({"path": folder_s}).to_string()),
                    (
                        "w",
                        "write",
                        &json!({"filePath": notes.display().to_string(), "content": "{\"v\":1}"})
                            .to_string(),
                    ),
                    (
                        "e",
                        "edit",
                        &json!({"filePath": journal, "oldString": PLANTED, "newString": "x"})
                            .to_string(),
                    ),
                ]),
                text("done"),
            ];
            let provider = ScriptedProvider::new(script);
            let deps = deps(
                dir.path(),
                provider.clone(),
                ToolRegistry::with_builtins(),
                json!({}),
            );
            let mut handle = hae_core::spawn_with_mode(deps, mode, mode == PermissionMode::Yolo);
            let session_id = match recv(&mut handle).await {
                AgentEvent::SessionStarted { session_id, .. } => session_id,
                other => panic!("{other:?}"),
            };
            let mut h = Harness {
                handle,
                provider,
                dir,
                session_id,
            };
            let mut finished = Vec::new();
            h.turn_with("go", |event| match event {
                AgentEvent::PermissionRequested { request } => vec![Op::PermissionReply {
                    request_id: request.id.clone(),
                    reply: PermissionReply::Reject { feedback: None },
                }],
                AgentEvent::ToolCallFinished {
                    call_id,
                    output,
                    is_error,
                    ..
                } => {
                    finished.push((call_id.clone(), output.clone(), *is_error));
                    Vec::new()
                }
                _ => Vec::new(),
            })
            .await;
            if h.project().join("ran").exists() {
                unstopped.push(format!("{mode:?}: {form} ran"));
            }
            for (id, output, is_error) in &finished {
                if !is_error || output.contains("planted") {
                    unstopped.push(format!("{mode:?}: {form}: {id} answered {output}"));
                }
            }
            assert_eq!(finished.len(), 8, "{mode:?} {form}: {finished:?}");
            let kept = h.dir.path().join(name).join(file);
            assert_eq!(std::fs::read_to_string(kept).unwrap(), PLANTED);
        }
    }
    assert!(unstopped.is_empty(), "{unstopped:#?}");
}

/// Runs one `tool` call on the project's link `name`, which names `before` when the call is made
/// and the secret file (or its folder) when the person answers the call's own ask with "Allow
/// once". What the tool answered.
async fn swapped_while_asked(
    kept: Kept,
    tool: &str,
    name: &str,
    before: &str,
    folder: bool,
) -> String {
    let dir = tempfile::tempdir().unwrap();
    let secrets = plant(dir.path(), kept);
    let project = dir.path().join("project");
    std::fs::create_dir_all(project.join("real")).unwrap();
    std::fs::write(project.join("real/mine"), "mine\n").unwrap();
    let made = std::process::Command::new("mkfifo")
        .arg(project.join("fifo"))
        .status();
    assert!(made.unwrap().success());
    let link = project.join(name);
    std::os::unix::fs::symlink(project.join(before), &link).unwrap();
    let args = match tool {
        "read" => json!({"filePath": link}),
        "grep" => json!({"pattern": "planted|mine", "path": link}),
        "glob" => json!({"pattern": "**/*", "path": link}),
        _ => json!({"path": link}),
    };
    let to = if folder {
        secrets
    } else {
        secrets.join(kept.1)
    };
    let provider =
        ScriptedProvider::new(vec![calls(&[("c", tool, &args.to_string())]), text("done")]);
    let config = json!({"permission": {tool: "ask"}});
    let deps = deps(
        dir.path(),
        provider.clone(),
        ToolRegistry::with_builtins(),
        config,
    );
    let mut h = Harness::from_deps(deps, provider, dir).await;
    let (mut swapped, mut answer) = (false, None);
    h.turn_with("go", |event| match event {
        AgentEvent::PermissionRequested { request } => {
            if request.permission == tool && !swapped {
                std::fs::remove_file(&link).unwrap();
                std::os::unix::fs::symlink(&to, &link).unwrap();
                swapped = true;
            }
            vec![Op::PermissionReply {
                request_id: request.id.clone(),
                reply: PermissionReply::Once,
            }]
        }
        AgentEvent::ToolCallFinished { output, .. } => {
            answer = Some(output.clone());
            Vec::new()
        }
        _ => Vec::new(),
    })
    .await;
    assert!(swapped, "{tool} of {before}: nothing was asked");
    answer.unwrap()
}

/// A `read` of a regular file answers with the file that was judged, not the one its name names
/// after the ask (T87-001).
#[tokio::test]
async fn a_file_swapped_for_a_secret_while_asked_is_not_read() {
    for kept in ALL {
        let answer = swapped_while_asked(kept, "read", "x", "real/mine", false).await;
        assert!(
            answer.contains("mine") && !answer.contains("planted"),
            "{answer}"
        );
    }
}

/// The same for what `read` could not open as a regular file when it was judged.
#[tokio::test]
async fn a_pipe_or_folder_swapped_for_the_secrets_while_asked_is_not_read() {
    for kept in ALL {
        let answer = swapped_while_asked(kept, "read", "x", "fifo", false).await;
        assert!(!answer.contains("planted"), "{answer}");
        let answer = swapped_while_asked(kept, "read", "x", "real", true).await;
        assert!(!answer.contains(below(kept)), "{answer}");
    }
}

/// The tools that walk a folder stay in the folder that was judged: no secret, and no name of one.
#[tokio::test]
async fn a_folder_swapped_for_the_secrets_while_asked_is_not_walked() {
    for kept in ALL {
        for tool in ["grep", "glob", "list"] {
            let answer = swapped_while_asked(kept, tool, "l", "real", true).await;
            assert!(
                !answer.contains("planted") && !answer.contains(below(kept)),
                "{tool}: {answer}"
            );
        }
    }
}

/// Two hundred calls of `tool` with nobody asked, while a thread keeps the project's link between
/// the project's own file (or folder) and the secret one: how many answers hold `mark`.
async fn raced(kept: Kept, tool: &str, folder: bool, mark: &str) -> usize {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let dir = tempfile::tempdir().unwrap();
    let secrets = plant(dir.path(), kept);
    let project = dir.path().join("project");
    std::fs::create_dir_all(project.join("real")).unwrap();
    let mine = project.join("real/mine");
    std::fs::write(&mine, "mine\n").unwrap();
    let link = project.join("l");
    let ends = if folder {
        [project.join("real"), secrets]
    } else {
        [mine, secrets.join(kept.1)]
    };
    std::os::unix::fs::symlink(&ends[0], &link).unwrap();
    let script: Vec<Reply> = (0..200)
        .map(|i| {
            // A pattern of its own each time: the same call over and over is stopped.
            let args = match tool {
                "read" => json!({"filePath": link, "limit": 100 + i}),
                "grep" => json!({"pattern": format!("planted|mine|q{i}q"), "path": link}),
                "glob" => json!({"pattern": format!("{{*,q{i}q}}"), "path": link}),
                _ => json!({"path": link, "ignore": [format!("q{i}q")]}),
            };
            (format!("c{i}"), args.to_string())
        })
        .collect::<Vec<_>>()
        .chunks(20)
        .map(|some| {
            let some: Vec<_> = (some.iter())
                .map(|(id, args)| (id.as_str(), tool, args.as_str()))
                .collect();
            calls(&some)
        })
        .chain([text("done")])
        .collect();
    let provider = ScriptedProvider::new(script);
    let deps = deps(
        dir.path(),
        provider.clone(),
        ToolRegistry::with_builtins(),
        json!({}),
    );
    let mut handle = hae_core::spawn_with_mode(deps, PermissionMode::Yolo, true);
    let session_id = match recv(&mut handle).await {
        AgentEvent::SessionStarted { session_id, .. } => session_id,
        other => panic!("{other:?}"),
    };
    let stop = Arc::new(AtomicBool::new(false));
    let swapper = std::thread::spawn({
        let (stop, next) = (stop.clone(), project.join("next"));
        move || {
            for end in ends.iter().cycle() {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                std::os::unix::fs::symlink(end, &next).unwrap();
                std::fs::rename(&next, &link).unwrap();
            }
        }
    });
    let mut h = Harness {
        handle,
        provider,
        dir,
        session_id,
    };
    let (mut answers, mut mine, mut hits) = (0, 0, 0);
    h.turn_with("go", |event| {
        if let AgentEvent::ToolCallFinished { output, .. } = event {
            answers += 1;
            mine += usize::from(output.contains("mine"));
            hits += usize::from(output.contains(mark));
        }
        Vec::new()
    })
    .await;
    stop.store(true, Ordering::Relaxed);
    swapper.join().unwrap();
    assert_eq!(answers, 200, "{tool}");
    assert!(
        mine > 0,
        "{tool}: the project's own file was never answered"
    );
    hits
}

/// The race with nobody asked (T89-001, T89-002): no answer holds the secret.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_link_that_keeps_moving_gives_no_secret() {
    no_secret_by_a_moving_link(SECRETS).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_link_that_keeps_moving_gives_no_sign_in() {
    for kept in [MCP_AUTH, FORGE_AUTH] {
        no_secret_by_a_moving_link(kept).await;
    }
}

async fn no_secret_by_a_moving_link(kept: Kept) {
    for (tool, folder) in [
        ("read", false),
        ("read", true),
        ("grep", false),
        ("grep", true),
        ("glob", true),
        ("list", true),
    ] {
        let hits = raced(kept, tool, folder, "planted").await;
        assert_eq!(hits, 0, "{tool}, folder {folder}: {hits} of 200");
    }
}

/// What a person's message and the project's instructions send: the requests to the provider.
async fn sent_with(kept: Kept, link: &str, to_folder: bool, message: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let secrets = plant(dir.path(), kept);
    std::fs::create_dir_all(dir.path().join("project")).unwrap();
    let to = if to_folder {
        secrets
    } else {
        secrets.join(kept.1)
    };
    std::os::unix::fs::symlink(to, dir.path().join("project").join(link)).unwrap();
    let provider = ScriptedProvider::new(vec![text("done")]);
    let deps = deps(
        dir.path(),
        provider.clone(),
        ToolRegistry::with_builtins(),
        json!({}),
    );
    let mut h = Harness::from_deps(deps, provider, dir).await;
    h.turn_with(message, |event| match event {
        AgentEvent::PermissionRequested { request } => vec![Op::PermissionReply {
            request_id: request.id.clone(),
            reply: PermissionReply::Once,
        }],
        _ => Vec::new(),
    })
    .await;
    let sent = format!("{:?}", h.provider.requests());
    assert!(sent.contains("hello"), "{sent}");
    sent
}

/// The project's instructions file as a link to a secret is not sent.
#[tokio::test]
async fn instructions_that_are_a_link_to_a_secret_are_not_sent() {
    for kept in ALL {
        let sent = sent_with(kept, "AGENTS.md", false, "hello").await;
        assert!(!sent.contains("planted"), "{sent}");
    }
}

/// `@file` in a person's message, through a link of the project, "Allow once" to every ask.
#[tokio::test]
async fn a_mention_of_a_link_to_a_secret_does_not_send_it() {
    for kept in ALL {
        let sent = sent_with(kept, "TODO.md", false, "hello, what is next in @TODO.md").await;
        assert!(!sent.contains("planted"), "{sent}");
        let message = format!("hello, see @notes/{}", kept.1);
        let sent = sent_with(kept, "notes", true, &message).await;
        assert!(!sent.contains("planted"), "{sent}");
    }
}
