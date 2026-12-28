//! T103: the second live two-person test's faults of headless turns, guards and reviews, against
//! the built binary (mock NVIDIA server, dummy key, a temporary home).
#![cfg(unix)]

mod common;

use common::*;
use serde_json::json;

/// What the model is told of an ask nobody can approve.
const REFUSED: &str = "refused: nobody is at the keyboard in this run";

/// T103-002: a refused ask is a tool result, and the turn goes on to its answer, its verdict and
/// its declared check: a `/review` that looked outside, and an `--auto` turn that asked to search
/// every project.
#[tokio::test(flavor = "multi_thread")]
async fn a_refused_ask_does_not_end_a_headless_turn() {
    let p = Project::new();
    git(&p, &["init", "-q", "-b", "main"]);
    p.write("a.txt", "one\n");
    git(&p, &["add", "."]);
    git(&p, &["commit", "-qm", "one"]);
    p.write("a.txt", "two\n");
    let server = MockNvidia::start(vec![
        calls(&[("g", "glob", json!({"pattern": "*", "path": "/etc"}))]),
        answer("No finding: a.txt says two."),
    ])
    .await;
    let run = hae(&p, &config(&server, json!({})), &["run", "/review"]).await;
    assert!(run.success, "{run:?}");
    assert_eq!(run.stdout.trim(), "No finding: a.txt says two.");
    let told = tool_messages(&server.requests()[1]).pop().unwrap().1;
    assert!(told.starts_with(REFUSED), "{told}");
    assert!(!run.stderr.contains("user rejected"), "{run:?}");

    // `--auto` with a declared check: the forced ask is refused, the check runs
    let dir = p.sessions_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let mut other: serde_json::Value = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| std::fs::read(e.unwrap().path()).ok())
        .find_map(|b| serde_json::from_slice(&b).ok())
        .expect("the review's session");
    other["id"] = json!("ses_other");
    other["project"] = json!("/elsewhere");
    std::fs::write(dir.join("ses_other.json"), other.to_string()).unwrap();
    let server = MockNvidia::start(vec![
        calls(&[(
            "s",
            "session_search",
            json!({"query": "two", "all_projects": true}),
        )]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let args = ["run", "--auto", "--check", "touch checked", "go"];
    let run = hae(&p, &config(&server, json!({})), &args).await;
    assert!(run.success && run.stdout.contains("done"), "{run:?}");
    assert!(p.path("checked").exists(), "{run:?}");
    let told = tool_messages(&server.requests()[1]).pop().unwrap().1;
    assert!(told.starts_with(REFUSED), "{told}");
}

/// T103-002: a turn that cannot start says why and does not look like success.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_that_cannot_start_exits_non_zero() {
    let p = Project::new();
    p.write(".env", "TOKEN=planted-value\n");
    let server = MockNvidia::start(vec![answer("unreached")]).await;
    let cfg = config(
        &server,
        json!({"command": {"look": {"template": "read @.env"}}}),
    );
    let run = hae(&p, &cfg, &["run", "/look"]).await;
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(
        run.stderr.contains("/look: reading .env was not allowed"),
        "{run:?}"
    );
    assert!(server.requests().is_empty());
}

/// T103-002: a model that only asks for what nobody can approve is stopped, with its own exit.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_of_refusals_only_stops() {
    let p = Project::new();
    let server = MockNvidia::start(
        (0..40)
            .map(|i| {
                calls(&[(
                    &format!("r{i}"),
                    "read",
                    json!({"filePath": format!("/etc/none-{i}")}),
                )])
            })
            .collect(),
    )
    .await;
    let run = hae(&p, &config(&server, json!({})), &["run", "go"]).await;
    assert_eq!(run.code, Some(3), "{run:?}");
    assert!(
        run.stderr.contains("[stopped] 30 requests in a row"),
        "{run:?}"
    );
    assert_eq!(server.requests().len(), 30);
}

fn git(p: &Project, args: &[&str]) {
    let out = std::process::Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t.invalid"])
        .args(args)
        .current_dir(&p.dir)
        .env("HOME", p.home.path())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

/// T103-003: a headless plan turn looks at a repository beside the project with `--auto`, and runs
/// git's listing commands; without `--auto` it is told why not. It writes nothing anywhere, and a
/// sibling's `.env` stays closed.
#[tokio::test(flavor = "multi_thread")]
async fn a_headless_plan_reads_a_sibling_repository_with_auto() {
    let p = Project::new();
    git(&p, &["init", "-q", "-b", "main"]);
    let beside = tempfile::tempdir().unwrap();
    let file = |name: &str| beside.path().join(name).display().to_string();
    std::fs::write(file("api.py"), "PRICE = 7\n").unwrap();
    std::fs::write(file(".env"), "KEY=planted-value\n").unwrap();
    let script = || {
        vec![
            calls(&[
                ("r", "read", json!({"filePath": file("api.py")})),
                (
                    "g",
                    "grep",
                    json!({"pattern": "PRICE", "path": beside.path()}),
                ),
                ("e", "read", json!({"filePath": file(".env")})),
                (
                    "w",
                    "write",
                    json!({"filePath": file("new.py"), "content": "x"}),
                ),
                (
                    "b",
                    "bash",
                    json!({"command": "git remote -v && git log --format='%h <%ae>' 2>/dev/null; git branch"}),
                ),
                (
                    "t",
                    "bash",
                    json!({"command": format!("touch {}", file("new.py"))}),
                ),
            ]),
            answer("The plan: use PRICE."),
        ]
    };
    for auto in [true, false] {
        let server = MockNvidia::start(script()).await;
        let mut args = vec!["run", "--permission-mode", "plan", "how?"];
        if auto {
            args.insert(1, "--auto");
        }
        let run = hae(&p, &config(&server, json!({})), &args).await;
        assert!(run.success, "{auto}: {run:?}");
        assert!(run.stdout.contains("The plan: use PRICE."), "{run:?}");
        let told: std::collections::BTreeMap<String, String> =
            tool_messages(&server.requests()[1]).into_iter().collect();
        assert_eq!(told["r"].contains("PRICE = 7"), auto, "{told:?}");
        assert_eq!(told["g"].contains("PRICE = 7"), auto, "{told:?}");
        if !auto {
            assert!(told["r"].contains("outside the project"), "{told:?}");
        }
        assert!(!format!("{told:?}").contains("planted-value"), "{told:?}");
        assert!(!told["b"].contains("not read-only"), "{told:?}");
        assert!(told["t"].contains("plan"), "{told:?}");
        assert!(!beside.path().join("new.py").exists());
    }
}

/// T103-004: `/review main` in a fresh clone of a branch, where only `origin/main` is there.
#[tokio::test(flavor = "multi_thread")]
async fn review_finds_the_base_branch_on_the_remote() {
    let p = Project::new();
    git(&p, &["init", "-q", "-b", "topic"]);
    p.write("a.txt", "one\n");
    git(&p, &["add", "."]);
    git(&p, &["commit", "-qm", "one"]);
    let (first, url) = ("refs/remotes/origin/main", "https://git.invalid/x.git");
    git(&p, &["update-ref", first, "HEAD"]);
    git(&p, &["remote", "add", "origin", url]);
    p.write("a.txt", "two\n");
    git(&p, &["commit", "-qam", "two"]);
    for base in ["main", "main...topic"] {
        let server = MockNvidia::start(vec![answer("Nothing to fix.")]).await;
        let review = format!("/review {base}");
        let run = hae(&p, &config(&server, json!({})), &["run", &review]).await;
        assert!(run.success, "{base}: {run:?}");
        assert!(server.requests()[0].to_string().contains("+two"), "{base}");
    }
}

/// T103-006: `find -not -path './.git/*'` asks for no edit of `.git/config`; a command that does
/// write it still does, and is refused.
#[tokio::test(flavor = "multi_thread")]
async fn a_find_that_leaves_git_out_asks_for_no_edit_of_it() {
    let p = Project::new();
    git(&p, &["init", "-q", "-b", "main"]);
    p.write("a.txt", "one\n");
    let find = "find . -type f -not -path './.git/*' -exec wc -l {} +";
    let server = MockNvidia::start(vec![
        calls(&[
            ("f", "bash", json!({"command": find})),
            (
                "w",
                "bash",
                json!({"command": format!("{find}; echo x >> ./.git/config")}),
            ),
        ]),
        answer("done"),
    ])
    .await;
    let run = hae(&p, &config(&server, json!({})), &["run", "--auto", "count"]).await;
    assert!(run.success, "{run:?}");
    let told = tool_messages(&server.requests()[1]);
    assert!(told[0].1.contains("a.txt"), "{told:?}");
    assert!(told[1].1.starts_with(REFUSED), "{told:?}");
    assert!(!p.read(".git/config").contains("x\n"), "{told:?}");
}

/// T103-007: a closed pipe ends any command without a word, with the code a shell gives a program
/// its closed pipe stopped.
#[test]
fn a_closed_pipe_ends_a_command_quietly() {
    let p = Project::new();
    p.write("a.txt", "one\n");
    let mut lists: Vec<&[&str]> = vec![&["--help"], &["models"], &["config"], &["sessions"]];
    lists.extend([
        &["knowledge", "chats"][..],
        &["knowledge", "me"],
        &["knowledge", "status"],
        &["team", "status"],
        &["forge", "status"],
        &["mcp", "list"],
        &["key", "list"],
        &["doctor"],
    ]);
    let mut stopped = 0;
    for args in lists {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_hae"))
            .args(args)
            .current_dir(&p.dir)
            .env_clear()
            .env("PATH", std::env::var("PATH").unwrap())
            .env("HOME", p.home.path())
            .stdin(std::process::Stdio::null())
            .stdout(writer)
            .stderr(std::process::Stdio::piped())
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!stderr.contains("panicked"), "{args:?}: {stderr}");
        assert_ne!(out.status.code(), Some(101), "{args:?}: {stderr}");
        stopped += u32::from(out.status.code() == Some(141));
    }
    assert!(
        stopped >= 4,
        "{stopped} commands printed into the closed pipe"
    );
}
