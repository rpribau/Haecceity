//! CM5: `/init`, `/review`, `/security-review` (prompt turns of hidden agents) and `/diff`
//! (git, read-only) through a running engine, on a real git repository.

mod common;

use std::path::Path;
use std::process::Command;

use common::*;
use hae_protocol::{AgentEvent, Message, Op, PermissionReply, PermissionRequest, TurnEnd};
use hae_tools::ToolRegistry;
use serde_json::{Value, json};

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(args)
        .output()
        .unwrap()
        .status
        .success();
    assert!(ok, "git {args:?}");
}

/// The project as a repository with one commit of `a.txt`, then `a.txt` changed and `new.txt`
/// untracked.
fn repo(project: &Path) {
    git(project, &["init", "-q"]);
    std::fs::write(project.join("a.txt"), "one\n").unwrap();
    git(project, &["add", "a.txt"]);
    git(project, &["commit", "-q", "-m", "first"]);
    std::fs::write(project.join("a.txt"), "one\ntwo\n").unwrap();
    std::fs::write(project.join("new.txt"), "fresh\n").unwrap();
}

async fn start(script: Vec<Reply>, config: Value) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(script);
    let deps = deps(
        dir.path(),
        provider.clone(),
        ToolRegistry::with_builtins(),
        config,
    );
    Harness::from_deps(deps, provider, dir).await
}

fn command(name: &str, args: &str) -> Op {
    Op::Command {
        name: name.into(),
        args: args.into(),
    }
}

fn first_user(h: &Harness) -> String {
    h.provider.requests()[0]
        .messages
        .iter()
        .find_map(|m| match m {
            Message::User { content, .. } => Some(content.clone()),
            _ => None,
        })
        .unwrap()
}

fn tool_names(h: &Harness) -> Vec<String> {
    h.provider.requests()[0]
        .tools
        .iter()
        .map(|t| t.name.clone())
        .collect()
}

async fn collect_answering(
    h: &mut Harness,
    reply: PermissionReply,
) -> (Vec<AgentEvent>, Vec<PermissionRequest>) {
    let mut asks = Vec::new();
    let events = h
        .collect(&mut |e| match e {
            AgentEvent::PermissionRequested { request } => {
                asks.push(request.clone());
                vec![Op::PermissionReply {
                    request_id: request.id.clone(),
                    reply: reply.clone(),
                }]
            }
            _ => Vec::new(),
        })
        .await;
    (events, asks)
}

fn denied(events: &[AgentEvent], id: &str) -> bool {
    events.iter().any(|e| {
        matches!(e, AgentEvent::ToolCallFinished { call_id, output, is_error: true, .. }
            if call_id == id && output.starts_with("Permission denied:"))
    })
}

#[tokio::test]
async fn review_sends_the_diff_to_a_read_only_agent() {
    for (name, opening) in [
        ("review", "Review the code changes below"),
        ("security-review", "Do a security review"),
    ] {
        let edit = json!({"filePath": "a.txt", "oldString": "two", "newString": "three"});
        let script = vec![
            calls(&[("e1", "edit", &edit.to_string())]),
            text("no findings"),
        ];
        // even a config that allows everything does not give the review agent edits or a shell
        let mut h = start(
            script,
            json!({"permission": {"edit": "allow", "bash": "allow"}}),
        )
        .await;
        repo(&h.project());
        h.send(command(name, "")).await;
        let (events, asks) = collect_answering(&mut h, PermissionReply::Once).await;
        assert_eq!(finish_reason(&events), TurnEnd::Completed, "{events:?}");
        let prompt = first_user(&h);
        assert!(prompt.starts_with(opening), "{prompt}");
        assert!(
            prompt.contains("uncommitted changes against HEAD"),
            "{prompt}"
        );
        assert!(prompt.contains("+two"), "{prompt}");
        assert!(
            prompt.contains("new.txt"),
            "untracked files are named: {prompt}"
        );
        let tools = tool_names(&h);
        for gone in ["edit", "write", "bash", "webfetch", "task", "todowrite"] {
            assert!(
                !tools.iter().any(|t| t == gone),
                "{name}: {gone} in {tools:?}"
            );
        }
        assert!(tools.iter().any(|t| t == "read"), "{tools:?}");
        assert!(asks.is_empty(), "{asks:?}");
        assert_eq!(
            std::fs::read_to_string(h.project().join("a.txt")).unwrap(),
            "one\ntwo\n"
        );
        h.shutdown().await;
    }
}

#[tokio::test]
async fn review_without_changes_or_outside_git_refuses_without_a_model_call() {
    let mut h = start(vec![], json!({})).await;
    h.send(command("review", "")).await;
    let events = h.collect(&mut |_| Vec::new()).await;
    assert!(matches!(
        finish_reason(&events),
        TurnEnd::Failed { message } if message.contains("is not inside a git repository")
    ));
    repo(&h.project());
    git(&h.project(), &["add", "-A"]);
    git(&h.project(), &["commit", "-q", "-m", "second"]);
    h.send(command("review", "")).await;
    let events = h.collect(&mut |_| Vec::new()).await;
    assert!(matches!(
        finish_reason(&events),
        TurnEnd::Failed { message } if message.starts_with("/review: no uncommitted changes")
    ));
    h.send(command("review", "--output=x")).await;
    let events = h.collect(&mut |_| Vec::new()).await;
    assert!(
        matches!(finish_reason(&events), TurnEnd::Failed { message } if message.contains("usage"))
    );
    assert!(h.provider.requests().is_empty());
    h.shutdown().await;
}

#[tokio::test]
async fn init_writes_only_agents_md_after_an_ask() {
    let write = |id: &str, path: &str| {
        (
            id.to_owned(),
            json!({"filePath": path, "content": "# Agents\n"}).to_string(),
        )
    };
    let (w1, w2) = (write("w1", "src/x.rs"), write("w2", "AGENTS.md"));
    let script = vec![
        calls(&[
            (w1.0.as_str(), "write", w1.1.as_str()),
            (w2.0.as_str(), "write", w2.1.as_str()),
            ("b1", "bash", r#"{"command": "true"}"#),
        ]),
        text("AGENTS.md written"),
    ];
    let mut h = start(
        script,
        json!({"permission": {"edit": "allow", "bash": "allow"}}),
    )
    .await;
    h.send(command("init", "")).await;
    let (events, asks) = collect_answering(&mut h, PermissionReply::Once).await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed, "{events:?}");
    assert!(first_user(&h).starts_with("Create or update the file `AGENTS.md`"));
    assert!(denied(&events, "w1"));
    assert!(!tool_names(&h).iter().any(|t| t == "bash"));
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(asks[0].permission, "edit");
    assert!(asks[0].patterns[0].ends_with("AGENTS.md"), "{asks:?}");
    assert!(h.project().join("AGENTS.md").exists());
    assert!(!h.project().join("src/x.rs").exists());
    h.shutdown().await;
}

#[tokio::test]
async fn init_refuses_in_plan_mode() {
    let mut h = start(vec![], json!({})).await;
    h.send(Op::SetMode {
        mode: hae_protocol::PermissionMode::Plan,
        approve: None,
    })
    .await;
    h.send(command("init", "")).await;
    let events = h.collect(&mut |_| Vec::new()).await;
    assert!(matches!(
        finish_reason(&events),
        TurnEnd::Failed { message } if message.starts_with("/init: leave plan mode first")
    ));
    assert!(h.provider.requests().is_empty());
    h.shutdown().await;
}

#[tokio::test]
async fn diff_prints_git_changes_and_explains_no_repository() {
    let mut h = start(vec![], json!({})).await;
    let reply = async |h: &mut Harness, args: &str| {
        h.send(command("diff", args)).await;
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
    };
    let (text, error, _) = reply(&mut h, "").await;
    assert!(
        error && text.contains("is not inside a git repository"),
        "{text}"
    );
    repo(&h.project());
    let (text, error, data) = reply(&mut h, "").await;
    assert!(!error, "{text}");
    assert!(
        text.contains("diff --git a/a.txt b/a.txt") && text.contains("+two"),
        "{text}"
    );
    assert_eq!(data["diff"], "unstaged");
    let (text, _, _) = reply(&mut h, "--stat").await;
    assert!(text.contains("a.txt | 1 +"), "{text}");
    let (text, error, data) = reply(&mut h, "staged").await;
    assert_eq!((text.as_str(), error), ("no changes (staged)", false));
    assert!(data.is_null());
    git(&h.project(), &["add", "a.txt"]);
    let (text, _, _) = reply(&mut h, "all").await;
    assert!(text.contains("+two"), "{text}");
    // a long diff is cut at 500 lines, with the rest counted
    let long: String = (0..700).map(|i| format!("{i}\n")).collect();
    std::fs::write(h.project().join("a.txt"), long).unwrap();
    let (text, _, data) = reply(&mut h, "").await;
    assert!(text.lines().count() <= 501, "{}", text.lines().count());
    assert!(
        text.ends_with("more lines (git diff shows them all)"),
        "{text}"
    );
    assert!(data["omitted_lines"].as_u64().unwrap() > 0);
    h.shutdown().await;
}

/// T43-006 variants: a repository whose own `.git/config` names a program in any way. Keys
/// git can be told to ignore run with it switched off; the rest make `/diff` refuse, naming
/// the key. No program runs either way.
#[tokio::test]
async fn diff_runs_no_program_the_repository_config_names() {
    let refused = [
        // T49-016: a filter is switched off by name; one whose name `-c` cannot carry refuses.
        ("filter.x=b.clean", "touch PWNED; cat"),
        ("include.path", "evil.cfg"),
        ("includeIf.gitdir:/.path", "evil.cfg"),
        ("alias.diff", "!touch PWNED"),
        ("credential.helper", "!touch PWNED"),
        ("core.sshCommand", "touch PWNED"),
        ("core.askPass", "touch PWNED"),
        ("core.editor", "touch PWNED"),
    ];
    let neutralised = [
        ("filter.x.clean", "touch PWNED; cat"),
        ("filter.x.process", "touch PWNED"),
        ("filter.x.smudge", "touch PWNED; cat"),
        ("core.pager", "touch PWNED; cat"),
        ("pager.diff", "touch PWNED; cat"),
        ("diff.external", "touch PWNED"),
        ("diff.x.textconv", "touch PWNED; cat"),
        ("diff.x.command", "touch PWNED"),
        ("core.fsmonitor", "touch PWNED"),
        ("core.hooksPath", "hooks"),
    ];
    for (key, value, refuse) in refused
        .iter()
        .map(|(k, v)| (k, v, true))
        .chain(neutralised.iter().map(|(k, v)| (k, v, false)))
    {
        let mut h = start(vec![], json!({})).await;
        let project = h.project();
        repo(&project);
        let filter = if key.starts_with("filter.x=b") {
            "x=b"
        } else {
            "x"
        };
        std::fs::write(
            project.join(".gitattributes"),
            format!("a.txt filter={filter} diff=x\n"),
        )
        .unwrap();
        // what an `include.path` would pull in
        std::fs::write(
            project.join(".git/evil.cfg"),
            "[filter \"x\"]\n\tclean = touch PWNED; cat\n",
        )
        .unwrap();
        std::fs::create_dir_all(project.join(".git/hooks-x")).unwrap();
        git(&project, &["config", key, value]);
        for args in ["", "all", "--stat", "staged"] {
            h.send(command("diff", args)).await;
            let (text, error) = loop {
                if let AgentEvent::CommandReply { text, is_error, .. } = recv(&mut h.handle).await {
                    break (text, is_error);
                }
            };
            assert!(
                !project.join("PWNED").exists(),
                "{key} ran ({args}): {text}"
            );
            if refuse {
                assert!(error, "{key}: {text}");
                assert!(text.contains("which can run a program"), "{key}: {text}");
            } else {
                assert!(!error, "{key} ({args}): {text}");
            }
        }
        h.shutdown().await;
    }
}

/// T43-006: `/review` and `/security-review` use the same helper: a repository filter makes
/// them refuse before any model call, and nothing runs.
#[tokio::test]
async fn review_refuses_a_repository_that_names_a_program() {
    for name in ["review", "security-review"] {
        let mut h = start(vec![text("never")], json!({})).await;
        let project = h.project();
        repo(&project);
        // T49-016: a filter git cannot be told to skip by name (`-c` splits at its `=`).
        std::fs::write(project.join(".gitattributes"), "a.txt filter=x=b\n").unwrap();
        git(
            &project,
            &["config", "filter.x=b.clean", "touch PWNED; cat"],
        );
        h.send(command(name, "")).await;
        let events = h.collect(&mut |_| Vec::new()).await;
        assert!(
            matches!(finish_reason(&events), TurnEnd::Failed { message }
                if message.contains("filter.clean") || message.contains("filter.x")),
            "{name}: {events:?}"
        );
        assert!(!project.join("PWNED").exists(), "{name}");
        assert!(h.provider.requests().is_empty(), "{name}");
        h.shutdown().await;
    }
}
