//! T108: the third live two-person test's faults of plan mode and headless turns, against the built
//! binary (mock NVIDIA server, dummy key, a temporary home).
#![cfg(unix)]

mod common;

use common::*;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;

fn git(p: &Project, dir: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t.invalid"])
        .args(args)
        .current_dir(dir)
        .env("HOME", p.home.path())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

/// A repository in `dir` with one commit named `subject` that adds `file`.
fn repository(p: &Project, dir: &Path, subject: &str, file: &str) {
    std::fs::create_dir_all(dir).unwrap();
    git(p, dir, &["init", "-q", "-b", "main"]);
    std::fs::write(dir.join(file), format!("line of {subject}\n")).unwrap();
    git(p, dir, &["add", file]);
    git(p, dir, &["commit", "-qm", subject]);
}

/// What each call of one step was told, by its id.
async fn told(
    p: &Project,
    args: &[&str],
    script: &[(&str, &str, serde_json::Value)],
) -> BTreeMap<String, String> {
    let server = MockNvidia::start(vec![calls(script), answer("done")]).await;
    let run = hae(p, &config(&server, json!({})), args).await;
    assert!(run.success, "{run:?}");
    tool_messages(&server.requests()[1]).into_iter().collect()
}

const PLAN: &[&str] = &["run", "--permission-mode", "plan", "how?"];
const PLAN_AUTO: &[&str] = &["run", "--permission-mode", "plan", "--auto", "how?"];

/// T108-001: a git command aimed at another repository reads that repository, or is refused in
/// words; it never answers with this project's history.
#[tokio::test(flavor = "multi_thread")]
async fn plan_git_runs_in_the_repository_it_was_aimed_at() {
    let p = Project::new();
    repository(&p, &p.dir.clone(), "project-commit", "a.txt");
    // a repository of its own inside the project, and one beside it
    let nested = p.path("vendor/orders");
    repository(&p, &nested, "nested-commit", "n.txt");
    let beside = tempfile::tempdir().unwrap();
    let sibling = beside.path().join("inventory");
    repository(&p, &sibling, "sibling-commit", "s.txt");
    std::fs::create_dir(p.path("src")).unwrap();
    let log = "git log --format=%s";
    let bash =
        |dir: &Path, command: &str| json!({"command": command, "workdir": dir.to_str().unwrap()});
    let script = [
        ("sibling", "bash", bash(&sibling, log)),
        ("patch", "bash", bash(&sibling, "git show HEAD")),
        ("nested", "bash", bash(&nested, log)),
        (
            "relative",
            "bash",
            json!({"command": log, "workdir": "vendor/orders"}),
        ),
        ("sub", "bash", bash(&p.path("src"), log)),
        (
            "cd",
            "bash",
            json!({"command": format!("cd vendor/orders && {log}")}),
        ),
        (
            "cdsub",
            "bash",
            json!({"command": format!("cd src && {log}")}),
        ),
        (
            "dash_c",
            "bash",
            json!({"command": "git -C vendor/orders log --format=%s"}),
        ),
        ("glob", "glob", json!({"pattern": "*.txt", "path": sibling})),
        (
            "grep",
            "grep",
            json!({"pattern": "line of", "path": sibling}),
        ),
        ("list", "list", json!({"path": sibling})),
        ("cat", "bash", bash(&nested, "cat n.txt")),
    ];
    let told = told(&p, PLAN_AUTO, &script).await;
    for (id, text) in &told {
        let own = ["sub", "cdsub"].contains(&id.as_str());
        assert_eq!(text.contains("project-commit"), own, "{id}: {text}");
    }
    assert_eq!(told["sibling"].trim(), "sibling-commit");
    assert!(
        told["patch"].contains("+line of sibling-commit"),
        "{told:?}"
    );
    assert_eq!(told["nested"].trim(), "nested-commit");
    assert_eq!(told["relative"].trim(), "nested-commit");
    assert!(told["glob"].contains("s.txt"), "{told:?}");
    assert!(told["grep"].contains("line of sibling-commit"), "{told:?}");
    assert!(told["list"].contains("s.txt"), "{told:?}");
    assert!(told["cat"].contains("line of nested-commit"), "{told:?}");
    // The two it does not run say what to run instead.
    for id in ["cd", "dash_c"] {
        assert!(
            told[id].starts_with("Permission denied") && told[id].contains("workdir"),
            "{id}: {}",
            told[id]
        );
    }
}

/// T108-001: the repository `workdir` leads to is checked as the project's is: one whose config
/// names a program is refused, and the program does not run.
#[tokio::test(flavor = "multi_thread")]
async fn plan_git_checks_the_config_of_the_repository_it_was_aimed_at() {
    let p = Project::new();
    repository(&p, &p.dir.clone(), "project-commit", "a.txt");
    let nested = p.path("vendor/bad");
    repository(&p, &nested, "nested-commit", "n.txt");
    let hit = p.path("ran");
    let program = format!("sh -c 'touch {}'", hit.display());
    git(&p, &nested, &["config", "diff.x.command", &program]);
    std::fs::write(nested.join(".gitattributes"), "* diff=x\n").unwrap();
    std::fs::write(nested.join("n.txt"), "changed\n").unwrap();
    let script = [(
        "g",
        "bash",
        json!({"command": "git diff", "workdir": "vendor/bad"}),
    )];
    let told = told(&p, PLAN_AUTO, &script).await;
    assert!(told["g"].contains("diff.x.command"), "{told:?}");
    assert!(!hit.exists());
}

/// T108-001: the guards judge a command from the folder it runs in, not from the project's.
#[tokio::test(flavor = "multi_thread")]
async fn the_guards_know_the_folder_a_command_runs_in() {
    let p = Project::new();
    repository(&p, &p.dir.clone(), "project-commit", "a.txt");
    let nested = p.path("vendor/orders");
    repository(&p, &nested, "nested-commit", "n.txt");
    std::fs::write(nested.join(".env.local"), "KEY=planted-value\n").unwrap();
    git(&p, &nested, &["add", ".env.local"]);
    git(&p, &nested, &["commit", "-qm", "keep it"]);
    let script = [
        (
            "config",
            "bash",
            json!({"command": "echo '[alias] x = y' >> config", "workdir": ".git"}),
        ),
        (
            "kept",
            "bash",
            json!({"command": "git show --text HEAD", "workdir": "vendor/orders"}),
        ),
    ];
    let told = told(&p, &["run", "--auto", "go"], &script).await;
    assert!(told["config"].starts_with("refused"), "{told:?}");
    assert!(!p.read(".git/config").contains("alias"));
    assert!(told["kept"].starts_with("refused"), "{told:?}");
    assert!(!format!("{told:?}").contains("planted-value"));
}

/// T108-002: a headless plan runs the git that only reads, patches included; what it refuses it
/// names, with the reason and what to run instead; and a kept `.env.local` is not printed.
#[tokio::test(flavor = "multi_thread")]
async fn a_headless_plan_runs_the_git_that_only_reads() {
    let p = Project::new();
    let dir = p.dir.clone();
    repository(&p, &dir, "first-commit", "a.txt");
    std::fs::write(dir.join("a.txt"), "second line\n").unwrap();
    std::fs::write(dir.join(".env.local"), "KEY=planted-value\n").unwrap();
    // Older than the index, else git reads it again to see whether it changed (T95 closes that).
    (std::fs::File::options()
        .write(true)
        .open(dir.join(".env.local"))
        .unwrap())
    .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(3600))
    .unwrap();
    git(&p, &dir, &["add", "a.txt"]);
    git(&p, &dir, &["add", "-f", ".env.local"]);
    git(&p, &dir, &["commit", "-qm", "second-commit"]);
    std::fs::write(dir.join("a.txt"), "third line\n").unwrap();
    let runs = [
        ("show", "git show", "+second line"),
        (
            "show_ref",
            "git show HEAD~1 -- a.txt",
            "+line of first-commit",
        ),
        ("diff", "git diff", "+third line"),
        (
            "diff_range",
            "git diff HEAD~1..HEAD | head -40",
            "+second line",
        ),
        // The form the `.env` note names (T95).
        (
            "diff_but",
            "git diff -- ':(top)' ':(top,exclude,icase)*.env' ':(top,exclude,icase)*.env.*'",
            "+third line",
        ),
        ("log_p", "git log -p -2", "+second line"),
        ("branch", "git branch --list \"ma*\"", "main"),
        ("file", "git show HEAD:a.txt", "second line"),
        (
            "both",
            "git status --short && git log --oneline -3",
            "second-commit",
        ),
    ];
    let refused = [
        ("write", "git commit -am x", "git commit"),
        ("branch_d", "git branch -D main", "git branch"),
        ("env", "git show HEAD:.env.local", ".env.local"),
        ("text", "git show --text HEAD", "a plain `git show`"),
        ("dash_c", "git -C ../other log", "workdir"),
        ("up", "ls -la ..", ".."),
        ("write_file", "touch x", "touch"),
    ];
    let commands = (runs.iter()).chain(&refused);
    let script: Vec<_> = commands
        .map(|(id, command, _)| (*id, "bash", json!({"command": command})))
        .collect();
    let told = told(&p, PLAN, &script).await;
    for (id, command, text) in runs {
        println!("== {command}\n{}", told[id]);
        assert!(told[id].contains(text), "{command}: {}", told[id]);
        assert!(!told[id].contains("efused"), "{command}: {}", told[id]);
    }
    for (id, command, names) in refused {
        let text = &told[id];
        println!("== {command}\n{text}");
        assert!(
            text.contains("efused") || text.starts_with("Permission denied"),
            "{command}: {text}"
        );
        assert!(text.contains(names), "{command}: {text}");
    }
    assert!(!format!("{told:?}").contains("planted"), "{told:?}");
    assert!(!p.path("x").exists());
}

/// T108-003: a headless plan tells the model that the run ends at `exit_plan` and that a question
/// is answered in words; text before the plan stays on a line of its own.
#[tokio::test(flavor = "multi_thread")]
async fn a_headless_plan_says_that_exit_plan_ends_the_run() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        Reply::Sse(vec![
            text("The briefing."),
            call(
                0,
                "p1",
                "exit_plan",
                &json!({"plan": "1. add a test"}).to_string(),
            ),
            finish("tool_calls"),
        ]),
        answer("never asked for"),
    ])
    .await;
    let run = hae(&p, &config(&server, json!({})), PLAN).await;
    assert!(run.success, "{run:?}");
    assert!(
        run.stdout.contains("The briefing.\n\n") && run.stdout.contains("1. add a test"),
        "{run:?}"
    );
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    let sent = requests[0].to_string();
    assert!(
        sent.contains("this run ends when you call exit_plan"),
        "{sent}"
    );
    assert!(sent.contains("End this run with your plan"), "{sent}");
}

/// T108-005: a command refused before its turn is said once.
#[tokio::test(flavor = "multi_thread")]
async fn a_review_of_nothing_is_said_once() {
    let p = Project::new();
    repository(&p, &p.dir.clone(), "first-commit", "a.txt");
    std::fs::write(p.path(".git/info/exclude"), "*\n").unwrap();
    let server = MockNvidia::start(vec![]).await;
    let run = hae(&p, &config(&server, json!({})), &["run", "/review"]).await;
    assert_eq!(run.code, Some(1), "{run:?}");
    assert_eq!(run.stderr.matches("/review: no ").count(), 1, "{run:?}");
}

/// T119-009: the text of the step after a tool call starts on its own line.
#[tokio::test]
async fn the_next_step_of_a_run_starts_on_its_own_line() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        Reply::Sse(vec![
            text("Still open."),
            call(0, "c1", "glob", &json!({"pattern": "*"}).to_string()),
            finish("tool_calls"),
        ]),
        answer("It exists."),
    ])
    .await;
    let run = hae(&p, &config(&server, json!({})), &["run", "--auto", "look"]).await;
    assert!(run.stdout.contains("Still open.\nIt exists."), "{run:?}");
}
