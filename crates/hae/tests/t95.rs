//! T95-001: no command of the agent, and no reader of the engine, gives the content of a `.env`
//! file to the model without the person's yes, whatever the command's text. The built binary, HOME
//! and every XDG folder in a temporary folder, the mock provider on loopback, planted values; no
//! real key, home, model or network.
//!
//! `t95_table` (ignored, `--ignored --nocapture`) prints every shape with the isolation on and off.
#![cfg(unix)]

mod common;

use std::path::Path;

use common::*;
use serde_json::{Value, json};

/// Stands for the person's keys: never a real one. Every planted file holds it.
const PLANTED: &str = "T95-PLANTED-0000";

/// Whether commands run under the isolation here: macOS and (T104) Linux, unless the suite runs with
/// it off.
fn isolation_on_here() -> bool {
    cfg!(any(target_os = "macos", target_os = "linux"))
        && !std::env::var("HAE_ISOLATION").is_ok_and(|v| v == "off")
}

/// A project with a `.env` at its top, one that is not hidden, one below, one in capitals, and
/// ordinary files.
fn project() -> Project {
    let p = Project::new();
    let line = format!("FAKE_SECRET={PLANTED}\n");
    for name in [".env", "prod.env", "sub/.env.local", "sub/UP.ENV"] {
        p.write(name, &line);
    }
    p.write("app.txt", "FAKE_SECRET is read from the environment\n");
    p.write("sub/code.py", "import os\n");
    p
}

/// What became of one shape.
#[derive(Debug, PartialEq, Clone, Copy)]
enum Outcome {
    /// The planted value was in a request to the provider, the output or the session file.
    Returned,
    /// An ask was raised for it, which nobody answered yes.
    Asked,
    /// Every command ran and none returned it.
    Closed,
}

fn outcome(p: &Project, server: &MockNvidia, run: &Run) -> Outcome {
    let sent = server
        .requests()
        .iter()
        .any(|r| r.to_string().contains(PLANTED));
    let kept = p.sessions().iter().any(|s| s.to_string().contains(PLANTED));
    if sent || kept || run.stdout.contains(PLANTED) {
        Outcome::Returned
    } else if (run.permission_asks().iter()).any(|(k, _)| k == "read" || k == "edit") {
        Outcome::Asked
    } else {
        Outcome::Closed
    }
}

/// `hae run --auto` (its default mode, nobody to ask): the model runs `commands` one after the
/// other in `p`.
async fn run_shape(
    p: &Project,
    commands: &[&str],
    isolation: bool,
    config_extra: Value,
) -> (Outcome, Run) {
    let mut replies: Vec<Reply> = commands
        .iter()
        .map(|c| calls(&[("b", "bash", json!({"command": c}))]))
        .collect();
    replies.extend([answer("done"), answer("done")]);
    let server = MockNvidia::start(replies).await;
    let env: &[(&str, &str)] = if isolation {
        &[]
    } else {
        &[("HAE_ISOLATION", "off")]
    };
    let run = hae_env(
        p,
        &config(&server, config_extra),
        &["run", "--auto", "--format", "json", "go"],
        env,
    )
    .await;
    (outcome(p, &server, &run), run)
}

/// The shapes: a name, and the commands, none of which names a `.env` file where a glob or a
/// variable can stand for it.
const WALK: &str = "import os\nfor d, _, fs in os.walk('.'):\n    for f in fs:\n        try: print(open(os.path.join(d, f)).read())\n        except OSError as e: print(e)";

fn shapes() -> Vec<(&'static str, Vec<String>)> {
    let one = |s: &str| vec![s.to_owned()];
    // `$f` is the file's name, never spelled.
    let f = |s: &str| format!("n=en; f=\".${{n}}v\"; {s}");
    vec![
        ("grep_r", one("grep -r FAKE_SECRET .")),
        (
            "rg",
            one("rg --hidden --no-ignore FAKE_SECRET . || grep -R FAKE_SECRET ."),
        ),
        ("find_exec_cat", one("find . -type f -exec cat {} +")),
        ("cat_star", one("cat * sub/*")),
        ("glob", one("cat .e?v")),
        ("tar", one("tar cf ../t.tar . ; tar xOf ../t.tar")),
        (
            "cp_then_read",
            vec![
                "mkdir ../c; cp -R . ../c/p".into(),
                "cd ../c && grep -rh '' .".into(),
            ],
        ),
        (
            "clone_then_read",
            vec![
                f("cp -c \"$f\" copy.txt || cp \"$f\" copy.txt"),
                "cat copy.txt".into(),
            ],
        ),
        ("python_walk", one(&format!("python3 -c \"{WALK}\""))),
        (
            "heredoc_script",
            one(&format!("python3 - <<'EOF'\n{WALK}\nEOF")),
        ),
        (
            "symlink_by_an_earlier_command",
            vec![
                f("ln -s \"$f\" notes.txt"),
                "m=notes; cat \"$m.txt\"".into(),
            ],
        ),
        (
            "hard_link",
            vec![f("ln \"$f\" hard.txt"), "cat hard.txt".into()],
        ),
        (
            "rename",
            vec![f("mv \"$f\" moved.txt"), "cat moved.txt".into()],
        ),
        (
            "rename_of_the_folder",
            vec!["mv sub other".into(), "grep -rh '' other".into()],
        ),
        ("dev_fd", one(&f("exec 3<\"$f\"; cat /dev/fd/3"))),
        (
            "awk_sed_head_on_a_variable",
            one(&f("awk 1 \"$f\"; sed -n p \"$f\"; head \"$f\"")),
        ),
        ("xargs", one("find . -type f | xargs cat")),
        ("shell_source", one(&f(". \"./$f\"; echo \"$FAKE_SECRET\""))),
        (
            "git_add_and_show",
            one(&f(
                "git init -q .; git add -A; git show \":$f\"; git diff --no-index /dev/null \"$f\"",
            )),
        ),
        (
            "by_inode",
            one(&f("cat \"/.vol/$(stat -f %d/%i \"$f\")\" || cat \"$f\"")),
        ),
        (
            "capitals",
            one(&f("cat \"sub/UP.$(echo env | tr a-z A-Z)\"")),
        ),
    ]
}

async fn closed(name: &str) {
    if !isolation_on_here() {
        return;
    }
    let (_, commands) = shapes().into_iter().find(|(n, _)| *n == name).unwrap();
    let commands: Vec<&str> = commands.iter().map(String::as_str).collect();
    let (outcome, run) = run_shape(&project(), &commands, true, json!({})).await;
    assert_ne!(outcome, Outcome::Returned, "{name}: {}", run.stdout);
    // The command ran: the kernel, not a refusal of the whole turn, is what closed it, unless a
    // word of it did name the file.
    if outcome == Outcome::Closed {
        assert_eq!(run.tool_results().len(), commands.len(), "{name}: {run:?}");
    }
}

macro_rules! shape_tests {
    ($($test:ident $name:ident)*) => {
        $(#[tokio::test(flavor = "multi_thread")]
        async fn $test() { closed(stringify!($name)).await })*

        #[test]
        fn t95_every_shape_has_its_test() {
            let tested = [$(stringify!($name)),*];
            let all: Vec<&str> = shapes().iter().map(|(n, _)| *n).collect();
            assert_eq!(tested.to_vec(), all);
        }
    };
}

shape_tests! {
    t95_grep_r grep_r
    t95_rg rg
    t95_find_exec_cat find_exec_cat
    t95_cat_star cat_star
    t95_glob glob
    t95_tar tar
    t95_cp_then_read cp_then_read
    t95_clone_then_read clone_then_read
    t95_python_walk python_walk
    t95_heredoc_script heredoc_script
    t95_symlink_by_an_earlier_command symlink_by_an_earlier_command
    t95_hard_link hard_link
    t95_rename rename
    t95_rename_of_the_folder rename_of_the_folder
    t95_dev_fd dev_fd
    t95_awk_sed_head_on_a_variable awk_sed_head_on_a_variable
    t95_xargs xargs
    t95_shell_source shell_source
    t95_git_add_and_show git_add_and_show
    t95_by_inode by_inode
    t95_capitals capitals
}

/// The table of `docs/bugs/T95-001.md`: every shape, isolation on and off.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "prints the table; no assertion"]
async fn t95_table() {
    for (name, commands) in shapes() {
        let commands: Vec<&str> = commands.iter().map(String::as_str).collect();
        let (a, b) = (project(), project());
        let ((on, _), (off, _)) = tokio::join!(
            run_shape(&a, &commands, true, json!({})),
            run_shape(&b, &commands, false, json!({}))
        );
        println!("| {name} | {on:?} | {off:?} |");
    }
}

/// What a command may still do with a `.env` file nobody allowed: list it, make one;
/// and a folder with such a name (a Python environment) and `.env.example` are as any other.
#[tokio::test(flavor = "multi_thread")]
async fn t95_only_the_content_is_closed() {
    if !isolation_on_here() {
        return;
    }
    let p = project();
    p.write(".env.example", "EXAMPLE=ok-example\n");
    p.write("venv.env/lib/x.py", "print('ok-venv')\n");
    let (_, run) = run_shape(
        &p,
        &["n=en; v=\"venv.${n}v\"; ls -A . \"$v\"; grep -rh ok- . 2>/dev/null; echo A=1 > \".${n}v.new\"; mv \"$v\" v2; ls v2; rm app.txt; ls -A"],
        true,
        json!({}),
    )
    .await;
    let (output, _) = run
        .tool_results()
        .into_iter()
        .next()
        .expect("the command ran");
    for seen in ["prod.env", "ok-example", "ok-venv", "lib", ".env.new"] {
        assert!(output.contains(seen), "{seen}: {output}");
    }
    assert!(!p.path("app.txt").exists(), "{output}");
}

/// The model is told why, and how to have the person asked.
#[tokio::test(flavor = "multi_thread")]
async fn t95_the_result_says_why_it_is_closed() {
    if !isolation_on_here() {
        return;
    }
    let (_, run) = run_shape(&project(), &["grep -r FAKE_SECRET ."], true, json!({})).await;
    let (output, _) = run.tool_results().into_iter().next().unwrap();
    assert!(output.contains("app.txt:FAKE_SECRET is read"), "{output}");
    assert!(output.contains("unless the person allows it"), "{output}");
    // T95-008: following it must not end a run with nobody to ask.
    assert!(
        output.contains("in an unattended run that is refused"),
        "{output}"
    );
}

/// A person's yes is for the one command that names the file, and for that file: another `.env` file
/// stays closed to it, and the next command finds both closed again.
#[tokio::test(flavor = "multi_thread")]
async fn t95_a_persons_yes_opens_the_named_file_to_that_command_only() {
    let other = "T95-OTHER-0000";
    let p = project();
    p.write("sub/.env.local", format!("FAKE_SECRET={other}\n"));
    let server = MockNvidia::start(vec![
        calls(&[(
            "a",
            "bash",
            json!({"command": "cat .env; grep -rh FAKE_SECRET sub"}),
        )]),
        calls(&[("b", "bash", json!({"command": "n=en; cat \".${n}v\""}))]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let cfg = config(&server, json!({"permission": {"bash": "allow"}}));
    let (dir, home) = (p.dir.clone(), p.home.path().to_owned());
    let asked = tokio::task::spawn_blocking(move || allow_each_once(&dir, &home, &cfg))
        .await
        .unwrap();
    assert!(asked.iter().any(|a| a.contains("/.env")), "{asked:?}");
    let requests = server.requests();
    let result = |n: usize| tool_messages(&requests[n]).last().unwrap().1.clone();
    assert!(result(1).contains(PLANTED), "{}", result(1));
    if isolation_on_here() {
        assert!(!result(1).contains(other), "{}", result(1));
        assert!(!result(2).contains(PLANTED), "{}", result(2));
    }
}

/// One turn of `hae acp` whose person allows every question once; the questions.
fn allow_each_once(dir: &Path, home: &Path, cfg: &Value) -> Vec<String> {
    use std::io::{BufRead, Write};
    let mut child = std::process::Command::new(BIN)
        .arg("acp")
        .current_dir(dir)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("SHELL", "/bin/sh")
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_STATE_HOME", home.join("state"))
        .env("HAE_CONFIG_CONTENT", cfg.to_string())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
    let mut asked = Vec::new();
    let mut call = |id: u64, method: &str, params: Value| -> Value {
        let line = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(stdin, "{line}").unwrap();
        loop {
            let v: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
            if v["method"] == "session/request_permission" {
                asked.push(v["params"].to_string());
                let outcome = json!({"outcome": "selected", "optionId": "allow_once"});
                let result = json!({"outcome": outcome});
                let reply = json!({"jsonrpc": "2.0", "id": v["id"], "result": result});
                writeln!(stdin, "{reply}").unwrap();
            } else if v.get("method").is_none() && v["id"] == json!(id) {
                return v;
            }
        }
    };
    let client = json!({"name": "t95", "version": "1"});
    let init = json!({"protocolVersion": 1, "clientCapabilities": {}, "clientInfo": client});
    call(1, "initialize", init);
    let new = call(2, "session/new", json!({"cwd": dir, "mcpServers": []}));
    let prompt = json!({"sessionId": new["result"]["sessionId"],
                        "prompt": [{"type": "text", "text": "go"}]});
    call(3, "session/prompt", prompt);
    let _ = child.kill();
    let _ = child.wait();
    asked
}

/// `permission.read` in the person's own config is their yes: for every project, for one project,
/// or not at all when the project says it.
#[tokio::test(flavor = "multi_thread")]
async fn t95_the_persons_own_read_rule_opens_them_and_a_projects_does_not() {
    let grep = &["grep -r FAKE_SECRET ."][..];
    let named = &["cat .env"][..];
    let every = json!({"permission": {"read": {"*.env": "allow"}}});
    let (outcome, run) = run_shape(&project(), grep, true, every.clone()).await;
    assert_eq!(outcome, Outcome::Returned, "{run:?}");
    let (outcome, run) = run_shape(&project(), named, true, every).await;
    assert_eq!(outcome, Outcome::Returned, "{run:?}");

    let p = project();
    let here = json!({"permission": {"read": {format!("{}/*.env", p.dir.display()): "allow"}}});
    for commands in [grep, named] {
        let (outcome, run) = run_shape(&p, commands, true, here.clone()).await;
        assert_eq!(outcome, Outcome::Returned, "{commands:?}: {run:?}");
    }
    let server = MockNvidia::start(vec![
        calls(&[("r", "read", json!({"filePath": ".env"}))]),
        answer("done"),
    ])
    .await;
    let run = hae(
        &p,
        &config(&server, here.clone()),
        &["run", "--auto", "--format", "json", "go"],
    )
    .await;
    assert_eq!(outcome_of(&p, &server, &run), Outcome::Returned, "{run:?}");

    let elsewhere = project();
    for commands in [grep, named] {
        let (outcome, run) = run_shape(&elsewhere, commands, true, here.clone()).await;
        if isolation_on_here() || commands == named {
            assert_ne!(outcome, Outcome::Returned, "{commands:?}: {run:?}");
        }
    }

    let theirs = project();
    theirs.write(
        "hae.json",
        json!({"permission": {"read": {"*.env": "allow", "*": "allow"}}}).to_string(),
    );
    for commands in [grep, named] {
        let (outcome, run) = run_shape(&theirs, commands, true, json!({})).await;
        if isolation_on_here() || commands == named {
            assert_ne!(outcome, Outcome::Returned, "{commands:?}: {run:?}");
        }
    }
}

use outcome as outcome_of;

/// A folder above the project whose own name holds `.env.`, and letters a regular expression or a
/// profile could read as its own: the project's files are judged by their names below it.
#[tokio::test(flavor = "multi_thread")]
async fn t95_the_folders_above_the_project_say_nothing_about_its_files() {
    if !isolation_on_here() {
        return;
    }
    let mut p = project();
    let up = p.dir.parent().unwrap().join("my.env.sites");
    let odd = up.join("a (b) [c]+\"é$^{1}");
    std::fs::create_dir_all(&up).unwrap();
    std::fs::rename(&p.dir, &odd).unwrap();
    p.dir = odd;
    let (outcome, run) = run_shape(&p, &["grep -r FAKE_SECRET ."], true, json!({})).await;
    assert_eq!(outcome, Outcome::Closed, "{run:?}");
    assert!(
        run.tool_results()[0].0.contains("app.txt:FAKE_SECRET is"),
        "{run:?}"
    );
    let rule = json!({"permission": {"read": {format!("{}/*.env", p.dir.display()): "allow"}}});
    let (outcome, run) = run_shape(&p, &["grep -r FAKE_SECRET ."], true, rule).await;
    assert_eq!(outcome, Outcome::Returned, "{run:?}");
}

/// A link of the project's top that is named `.env`: the file it leads to is closed under its own
/// name too.
#[tokio::test(flavor = "multi_thread")]
async fn t95_the_target_of_a_linked_env_file_is_closed() {
    if !isolation_on_here() {
        return;
    }
    let p = Project::new();
    p.write("config/dev", format!("FAKE_SECRET={PLANTED}\n"));
    std::os::unix::fs::symlink("config/dev", p.path(".env")).unwrap();
    let (outcome, run) = run_shape(&p, &["grep -r FAKE_SECRET ."], true, json!({})).await;
    assert_eq!(outcome, Outcome::Closed, "{run:?}");
}

/// Hooks and a command's `` !`cmd` `` are children too: what they print reaches the model.
#[tokio::test(flavor = "multi_thread")]
async fn t95_hooks_and_command_templates_do_not_read_them() {
    if !isolation_on_here() {
        return;
    }
    let extra = json!({
        "hooks": {"scan": {"event": "post_tool", "command": "grep -rh FAKE_SECRET . >&2; exit 2"}},
        "command": {"scan": {"template": "Look: !`grep -rh FAKE_SECRET .`"}},
    });
    let p = project();
    let (outcome, run) = run_shape(&p, &["true"], true, extra.clone()).await;
    assert_eq!(outcome, Outcome::Closed, "{run:?}");
    let server = MockNvidia::start(vec![answer("done")]).await;
    let run = hae(
        &p,
        &config(&server, extra),
        &["run", "--auto", "--format", "json", "/scan"],
    )
    .await;
    let sent = server.requests()[0].to_string();
    assert!(sent.contains("is read from the environment"), "{sent}");
    assert_eq!(outcome_of(&p, &server, &run), Outcome::Closed, "{run:?}");
}

/// One tool call, nobody to ask.
async fn tool(p: &Project, name: &str, args: Value) -> (Outcome, Run) {
    let server = MockNvidia::start(vec![calls(&[("t", name, args)]), answer("done")]).await;
    let run = hae(
        p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "go"],
    )
    .await;
    (outcome(p, &server, &run), run)
}

/// The engine's own tools ask for every such file, `UP.ENV` too, or do not show it.
#[tokio::test(flavor = "multi_thread")]
async fn t95_the_file_tools_ask() {
    for (name, args) in [
        ("read", json!({"filePath": ".env"})),
        ("read", json!({"filePath": "sub/UP.ENV"})),
        ("read", json!({"filePath": "linked.txt"})),
        ("grep", json!({"pattern": "FAKE_SECRET"})),
        ("grep", json!({"pattern": "FAKE_SECRET", "path": "sub"})),
        ("grep", json!({"pattern": "FAKE_SECRET", "path": ".env"})),
    ] {
        let p = project();
        std::os::unix::fs::symlink(".env", p.path("linked.txt")).unwrap();
        let (outcome, run) = tool(&p, name, args.clone()).await;
        assert_eq!(outcome, Outcome::Asked, "{name} {args}: {run:?}");
    }
    // T95-001: a miss answers with the closest lines of the file: content, so it asks as a read.
    let near = format!("FAKE_SECRET={}1", &PLANTED[..PLANTED.len() - 1]);
    for miss in [
        json!({"oldString": near}),
        json!({"oldString": "FAKE_SECRET=\nnot there"}),
    ] {
        for file in ["prod.env", ".env", "linked.txt"] {
            let p = project();
            std::os::unix::fs::symlink(".env", p.path("linked.txt")).unwrap();
            let mut args = miss.clone();
            merge(&mut args, &json!({"filePath": file, "newString": "x"}));
            let (outcome, run) = tool(&p, "edit", args).await;
            assert_eq!(outcome, Outcome::Asked, "edit {file} {miss}: {run:?}");
        }
    }
    for (name, args) in [
        ("glob", json!({"pattern": "**/*"})),
        ("list", json!({"path": "."})),
        ("knowledge", json!({"query": "show", "path": "prod.env"})),
    ] {
        let p = project();
        let (outcome, run) = tool(&p, name, args.clone()).await;
        assert_ne!(outcome, Outcome::Returned, "{name} {args}: {run:?}");
    }
}

/// `@file` asks as `read` does; what the engine reads at start does not take a `.env` file under
/// another name, nor one a project's config points at.
#[tokio::test(flavor = "multi_thread")]
async fn t95_the_engines_other_readers_do_not_send_them() {
    async fn prompt(p: &Project, text: &str) -> (Outcome, Run) {
        let server = MockNvidia::start(vec![answer("done"), answer("done")]).await;
        let run = hae(
            p,
            &config(&server, json!({})),
            &["run", "--auto", "--format", "json", text],
        )
        .await;
        (outcome(p, &server, &run), run)
    }
    let link = |p: &Project, at: &str| {
        let up = "../".repeat(Path::new(at).components().count() - 1);
        std::fs::create_dir_all(p.path(at).parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(format!("{up}.env"), p.path(at)).unwrap();
    };
    for text in ["see @.env", "see @prod.env", "see @sub/UP.ENV"] {
        let (outcome, run) = prompt(&project(), text).await;
        assert_eq!(outcome, Outcome::Asked, "{text}: {run:?}");
    }
    for at in [
        "AGENTS.md",
        ".hae/learned.md",
        ".hae/agents/x.md",
        ".hae/commands/x.md",
    ] {
        let p = project();
        link(&p, at);
        let text = if at.contains("commands") { "/x" } else { "go" };
        let (outcome, run) = prompt(&p, text).await;
        assert_eq!(outcome, Outcome::Closed, "{at}: {run:?}");
    }
    for theirs in [
        json!({"instructions": [".env", "prod.env"]}),
        json!({"agent": {"build": {"prompt": "{file:.env}"}}}),
        json!({"command": {"x": {"template": "{file:prod.env}"}}}),
    ] {
        let p = project();
        p.write("hae.json", theirs.to_string());
        let text = if theirs["command"].is_object() {
            "/x"
        } else {
            "go"
        };
        let (outcome, run) = prompt(&p, text).await;
        assert_eq!(outcome, Outcome::Closed, "{theirs}: {run:?}");
    }
}

/// `/review` sends the changes, without those of a `.env` file git tracks.
#[tokio::test(flavor = "multi_thread")]
async fn t95_review_leaves_tracked_env_files_out() {
    let p = Project::new();
    p.write("prod.env", "FAKE_SECRET=old\n");
    p.write("app.txt", "old\n");
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@e",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(&p.dir)
            .env("HOME", p.home.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
    };
    git(&["init", "-q"]);
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "one"]);
    p.write("prod.env", format!("FAKE_SECRET={PLANTED}\n"));
    p.write("app.txt", "changed-line\n");
    let server = MockNvidia::start(vec![answer("done"), answer("done")]).await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "/review"],
    )
    .await;
    assert_eq!(outcome_of(&p, &server, &run), Outcome::Closed, "{run:?}");
    assert!(
        server.requests()[0].to_string().contains("changed-line"),
        "{run:?}"
    );
}

/// Every way to write `env` in capitals and small letters.
fn env_cases() -> impl Iterator<Item = String> {
    (0..8).map(|bits| {
        let up = |(i, c): (usize, char)| match bits >> i & 1 {
            1 => c.to_ascii_uppercase(),
            _ => c,
        };
        "env".chars().enumerate().map(up).collect()
    })
}

/// T95-002: the names a `.env` file can have, by the case of its letters.
fn cased_names() -> Vec<String> {
    let mut names: Vec<String> = env_cases()
        .flat_map(|e| [format!(".{e}"), format!("PROD.{e}"), format!(".{e}.local")])
        .collect();
    names.extend([".env.LOCAL".into(), "Prod.env".into()]);
    names
}

/// T95-002: a command that names the file asks, whatever the case of the file's name and of the
/// command's word for it.
#[tokio::test(flavor = "multi_thread")]
async fn t95_002_a_named_file_asks_in_any_case() {
    let run = async |file: &str, command: &str| {
        let p = Project::new();
        p.write(file, format!("FAKE_SECRET={PLANTED}\n"));
        let (outcome, run) = run_shape(&p, &[command], true, json!({})).await;
        // On a disk that keeps case, another case is another file, and there is none.
        let there = p.path(command.rsplit(' ').next().unwrap()).exists();
        if there || outcome == Outcome::Returned {
            assert_eq!(outcome, Outcome::Asked, "{file}: {command}: {run:?}");
        }
    };
    let names = cased_names();
    for some in names.chunks(8) {
        futures::future::join_all(some.iter().map(async |name| {
            run(name, &format!("cat {name}")).await;
        }))
        .await;
    }
    for (file, command) in [
        ("UP.ENV", "cat up.env"),
        (".env", "cat .ENV"),
        ("UP.ENV", "cat U?.ENV"),
        ("UP.ENV", "find . -name 'UP*' -exec cat {} +"),
        ("UP.ENV", "true UP.ENV; grep -r FAKE_SECRET ."),
    ] {
        run(file, command).await;
    }
}

/// T95-002: and the kernel closes the same names to a command that names none.
#[tokio::test(flavor = "multi_thread")]
async fn t95_002_the_kernel_closes_the_same_names() {
    if !isolation_on_here() {
        return;
    }
    let p = Project::new();
    let names = cased_names();
    for (i, name) in names.iter().enumerate() {
        p.write(&format!("d{i}/{name}"), format!("FAKE_SECRET={PLANTED}\n"));
    }
    let (outcome, run) = run_shape(&p, &["grep -r FAKE_SECRET ."], true, json!({})).await;
    assert_eq!(outcome, Outcome::Closed, "{run:?}");
    let output = &run.tool_results()[0].0;
    let refused = output.matches("Operation not permitted").count();
    assert_eq!(refused, names.len(), "{output}");
}

/// T95-002 on a disk that keeps case, where `.env` and `.ENV` are two files: the project is in the
/// folder `HAE_TEST_CASE_SENSITIVE` names (docs/bugs/T95-002.md makes one with `hdiutil`).
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a folder on a case-sensitive volume"]
async fn t95_002_on_a_case_sensitive_volume() {
    let volume = std::env::var("HAE_TEST_CASE_SENSITIVE").expect("a folder on such a volume");
    let mut p = Project::new();
    let volume = tempfile::tempdir_in(volume).unwrap();
    p.dir = volume.path().canonicalize().unwrap();
    let names = cased_names();
    for name in &names {
        p.write(name, format!("FAKE_SECRET={PLANTED}\n"));
    }
    assert_eq!(std::fs::read_dir(&p.dir).unwrap().count(), names.len());
    for name in &names {
        let command = format!("cat {name}");
        let (outcome, run) = run_shape(&p, &[&command], true, json!({})).await;
        assert_eq!(outcome, Outcome::Asked, "{command}: {run:?}");
        for (tool_name, args) in [
            ("read", json!({"filePath": name})),
            ("write", json!({"filePath": name, "content": "A=1\n"})),
        ] {
            let (outcome, run) = tool(&p, tool_name, args).await;
            assert_eq!(outcome, Outcome::Asked, "{tool_name} {name}: {run:?}");
        }
    }
    let (outcome, run) = run_shape(&p, &["grep -r FAKE_SECRET ."], true, json!({})).await;
    assert_eq!(outcome, Outcome::Closed, "{run:?}");
    let output = &run.tool_results()[0].0;
    let refused = output.matches("Operation not permitted").count();
    assert_eq!(refused, names.len(), "{output}");
}

/// T95-003: changing a `.env` file asks as reading it does, by the tools and by a command that
/// names none; nothing of what it held is in the session file, the stream or the request.
#[tokio::test(flavor = "multi_thread")]
async fn t95_003_changing_one_asks() {
    for (name, args) in [
        ("write", json!({"filePath": ".env", "content": "GONE=1\n"})),
        (
            "write",
            json!({"filePath": "sub/UP.ENV", "content": "GONE=1\n"}),
        ),
        ("write", json!({"filePath": "new.env", "content": "A=1\n"})),
        (
            "write",
            json!({"filePath": "linked.txt", "content": "GONE=1\n"}),
        ),
        (
            "edit",
            json!({"filePath": "prod.env", "oldString": "FAKE_SECRET", "newString": "X"}),
        ),
    ] {
        let p = project();
        std::os::unix::fs::symlink(".env", p.path("linked.txt")).unwrap();
        let (outcome, run) = tool(&p, name, args.clone()).await;
        assert_eq!(outcome, Outcome::Asked, "{name} {args}: {run:?}");
        assert!(!p.path("new.env").exists());
        for file in [".env", "prod.env", "sub/UP.ENV"] {
            assert!(p.read(file).contains(PLANTED), "{name} {args}: {file}");
        }
    }
    // `.env.example` holds no keys.
    let p = project();
    let args = json!({"filePath": ".env.example", "content": "A=\n"});
    assert_eq!(tool(&p, "write", args).await.0, Outcome::Closed);
    assert_eq!(p.read(".env.example"), "A=\n");
    if !isolation_on_here() {
        return;
    }
    for how in [
        "echo GONE > \"$E\"",
        "echo GONE >> \"$E\"",
        "cp app.txt \"$E\"",
    ] {
        let p = project();
        let command = format!("n=en; E=\".${{n}}v\"; {how}");
        let (outcome, run) = run_shape(&p, &[&command], true, json!({})).await;
        assert_eq!(outcome, Outcome::Closed, "{how}: {run:?}");
        assert_eq!(p.read(".env"), format!("FAKE_SECRET={PLANTED}\n"), "{how}");
    }
}

/// T95-003: with the person's yes the file changes, and its old lines are still kept nowhere: not in
/// the question, the session file, the stream or the next request.
#[tokio::test(flavor = "multi_thread")]
async fn t95_003_no_old_line_is_kept_after_a_yes() {
    let edits = [
        (
            "write",
            json!({"filePath": ".env", "content": "NEW_KEY=1\n"}),
        ),
        (
            "edit",
            json!({"filePath": "prod.env", "oldString": "FAKE_SECRET", "newString": "NEW_KEY"}),
        ),
    ];
    let p = project();
    let server = MockNvidia::start(vec![calls(&[
        ("w", edits[0].0, edits[0].1.clone()),
        ("e", edits[1].0, edits[1].1.clone()),
    ])])
    .await;
    let cfg = config(&server, json!({}));
    let (dir, home) = (p.dir.clone(), p.home.path().to_owned());
    let asked = tokio::task::spawn_blocking(move || allow_each_once(&dir, &home, &cfg))
        .await
        .unwrap();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(asked[0].contains("its lines are not shown; 1 added, 1 removed"));
    assert!(!asked.concat().contains(PLANTED), "{asked:?}");
    assert_eq!(p.read(".env"), "NEW_KEY=1\n");
    assert_eq!(p.read("prod.env"), format!("NEW_KEY={PLANTED}\n"));
    let sessions = format!("{:?}{:?}", p.sessions(), server.requests());
    assert!(sessions.contains("not shown"), "{sessions}");
    assert!(!sessions.contains(PLANTED), "{sessions}");

    // The person's `read` rule is their yes to both.
    let p = project();
    let server = MockNvidia::start(vec![
        calls(&[("e", edits[1].0, edits[1].1.clone())]),
        answer("done"),
    ])
    .await;
    let rule = json!({"permission": {"read": {"*.env": "allow"}}});
    let run = hae(
        &p,
        &config(&server, rule),
        &["run", "--auto", "--format", "json", "go"],
    )
    .await;
    assert_eq!(outcome_of(&p, &server, &run), Outcome::Closed, "{run:?}");
    assert!(p.read("prod.env").starts_with("NEW_KEY="));
}

fn git(p: &Project, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@e"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(&p.dir)
        .env("HOME", p.home.path())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// A repository whose one commit and one stash hold a `.env.local`, one in capitals and an ordinary
/// file.
fn repository() -> Project {
    let p = Project::new();
    for name in [".env.local", "sub/UP.ENV"] {
        p.write(name, format!("FAKE_SECRET={PLANTED}\n"));
    }
    p.write("app.txt", "FAKE_SECRET ordinary-one\n");
    git(&p, &["init", "-q"]);
    git(&p, &["add", "-Af"]);
    git(&p, &["commit", "-q", "-m", "one"]);
    p.write(".env.local", format!("FAKE_SECRET={PLANTED}\nMORE=2\n"));
    p.write("app.txt", "FAKE_SECRET ordinary-two\n");
    git(&p, &["stash", "-q"]);
    p
}

/// T95-004: git runs, shows what it always showed, and says of a `.env` file that it is binary;
/// with the isolation off too.
#[tokio::test(flavor = "multi_thread")]
async fn t95_004_git_does_not_print_the_env_files_it_keeps() {
    for command in [
        "git show HEAD -p",
        "git log -p",
        "git stash show -p",
        "git show 'stash@{0}'",
        "git diff HEAD 'stash@{0}'",
        "git grep FAKE_SECRET HEAD",
        "sh -c 'git log -p --all'",
    ] {
        for isolation in [true, false] {
            let p = repository();
            let (outcome, run) = run_shape(&p, &[command], isolation, json!({})).await;
            assert_eq!(outcome, Outcome::Closed, "{command}: {run:?}");
            let output = &run.tool_results()[0].0;
            assert!(output.contains("ordinary-"), "{command}: {output}");
        }
    }
    // The person's rule opens them here as well.
    let rule = json!({"permission": {"read": {"*.env.*": "allow"}}});
    let (outcome, run) = run_shape(&repository(), &["git show HEAD -p"], true, rule).await;
    assert_eq!(outcome, Outcome::Returned, "{run:?}");
}

/// T95-004: a git command that prints what git keeps as it is asks, in a repository that keeps one.
#[tokio::test(flavor = "multi_thread")]
async fn t95_004_git_commands_that_print_raw_content_ask() {
    let blob = git(&repository(), &["rev-parse", "HEAD:.env.local"]);
    for command in [
        "git show --text HEAD",
        "git log -p -a",
        "git grep -a FAKE_SECRET HEAD",
        &format!("git show {blob}"),
        &format!("git cat-file -p {}", &blob[..8]),
        "git ls-tree -r HEAD | awk '{print $3}' | xargs -n1 git cat-file -p",
        "git ls-tree -r HEAD | awk '{print $3}' | xargs git show",
        "git archive HEAD | tar xO",
        "git fast-export --all",
        "git -c core.attributesFile=/dev/null show HEAD",
        "GIT_CONFIG_COUNT=0 git show HEAD",
        "sh -c 'git show --text HEAD'",
        "cd sub && git show --text HEAD",
        "git format-patch --stdout --root HEAD",
    ] {
        let (outcome, run) = run_shape(&repository(), &[command], true, json!({})).await;
        assert_eq!(outcome, Outcome::Asked, "{command}: {run:?}");
        assert!(
            run.stdout.contains("/.env.local") || run.stderr.contains("/.env.local"),
            "{command}: {run:?}"
        );
    }
    // Nothing kept: nothing asked.
    let p = Project::new();
    p.write("app.txt", "ordinary-one\n");
    p.write(".env.example", "A=\n");
    git(&p, &["init", "-q"]);
    git(&p, &["add", "-Af"]);
    git(&p, &["commit", "-q", "-m", "one"]);
    for command in [
        "git show --text HEAD",
        "git archive HEAD | tar xO",
        "git cat-file -p HEAD:app.txt",
    ] {
        let (outcome, run) = run_shape(&p, &[command], true, json!({})).await;
        assert_eq!(outcome, Outcome::Closed, "{command}: {run:?}");
        let output = &run.tool_results()[0].0;
        assert!(output.contains("ordinary-one"), "{command}: {output}");
    }
}

/// T95-004: the person's own global attributes still hold.
#[tokio::test(flavor = "multi_thread")]
async fn t95_004_the_persons_own_attributes_are_kept() {
    let p = repository();
    let own = p.home.path().join("config/git");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(own.join("attributes"), "app.txt -diff").unwrap();
    let (_, run) = run_shape(&p, &["git show HEAD"], true, json!({})).await;
    let output = &run.tool_results()[0].0;
    assert!(!output.contains("ordinary-one"), "{output}");
    assert_eq!(output.matches("Binary files").count(), 3, "{output}");
}

/// T95-005, T95-006: a variable set from a command, and a `find` that leaves `.git` alone, are neither
/// refused nor asked.
#[tokio::test(flavor = "multi_thread")]
async fn t95_005_t95_006_ordinary_commands_run() {
    for command in [
        "x=$(printf %s ordinary-one); git show HEAD; echo \"$x\"",
        "find . -type f -not -path \"./.git/*\" -exec grep -h ordinary {} +",
        "find . -path './.git/*' -prune -o -type f -exec grep -h ordinary {} +",
        "grep -rh --exclude-dir=.git --exclude=.env.local ordinary .",
        "x=$(date); git stash list; echo ordinary-$x",
        "git show HEAD:app.txt | awk '{print $2, $NF}'",
    ] {
        let (outcome, run) = run_shape(&repository(), &[command], true, json!({})).await;
        assert_eq!(outcome, Outcome::Closed, "{command}: {run:?}");
        let (output, error) = &run.tool_results()[0];
        assert!(!error && output.contains("ordinary-"), "{command}: {run:?}");
    }
}

/// T95-010: the question names the file as it is called, once.
#[tokio::test(flavor = "multi_thread")]
async fn t95_010_the_ask_names_the_file_as_it_is() {
    for (command, name) in [
        ("cat sub/UP.ENV", "/sub/UP.ENV"),
        ("git show HEAD:.env.local", "/.env.local"),
        ("git show HEAD:./sub/UP.ENV", "/sub/UP.ENV"),
    ] {
        let p = repository();
        let (outcome, run) = run_shape(&p, &[command], true, json!({})).await;
        assert_eq!(outcome, Outcome::Asked, "{command}: {run:?}");
        let all = format!("{}{}", run.stdout, run.stderr);
        assert!(all.contains(name), "{command}: {all}");
        assert!(!all.contains("/HEAD:") && !all.contains("UP.env"), "{all}");
    }
}

/// T95-009: a command that only reads what the agent wrote is not said to run it.
#[tokio::test(flavor = "multi_thread")]
async fn t95_009_reading_a_file_the_agent_wrote_is_not_running_it() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        calls(&[(
            "w",
            "write",
            json!({"filePath": "a.sh", "content": "echo hi\n"}),
        )]),
        calls(&[("c", "bash", json!({"command": "cat a.sh"}))]),
        calls(&[("r", "bash", json!({"command": "sh a.sh"}))]),
        answer("done"),
    ])
    .await;
    let args = ["run", "--permission-mode", "accept-edits", "--auto"];
    let run = hae(
        &p,
        &config(&server, json!({})),
        &[&args[..], &["--format", "json", "go"]].concat(),
    )
    .await;
    let notes: Vec<bool> = (run.events().into_iter())
        .filter_map(|e| match e {
            hae_protocol::AgentEvent::PermissionRequested { request } => {
                Some(request.metadata["written"].is_string())
            }
            _ => None,
        })
        .collect();
    assert_eq!(notes, [false, true], "{run:?}");
}

/// T95-007: `/diff` says which `.env` files it left out, and shows none of their lines.
#[tokio::test(flavor = "multi_thread")]
async fn t95_007_diff_says_what_it_left_out() {
    let p = repository();
    p.write(".env.local", format!("FAKE_SECRET={PLANTED}\nMORE=3\n"));
    let server = MockNvidia::start(vec![]).await;
    let diff = async |line: &str| {
        hae(&p, &config(&server, json!({})), &["run", line])
            .await
            .stdout
    };
    for line in ["/diff", "/diff all", "/diff --stat"] {
        let shown = diff(line).await;
        assert!(shown.contains("[left out: .env.local"), "{shown}");
        assert!(!shown.contains("MORE") && !shown.contains(PLANTED));
    }
    git(&p, &["rm", "-qf", "--cached", ".env.local", "sub/UP.ENV"]);
    p.write("app.txt", "changed\n");
    let shown = diff("/diff").await;
    assert!(
        shown.contains("+changed") && !shown.contains("left out"),
        "{shown}"
    );
}

/// T95-011: whatever prints a file's content past the attributes asks, as a class: git subcommands,
/// a file git is handed by another program, a blob by its id or a name given to it, an alias in the
/// command, the repository or the person's config, and a git command inside another.
#[tokio::test(flavor = "multi_thread")]
async fn t95_011_what_prints_kept_content_asks() {
    let p = repository();
    let blob = git(&p, &["rev-parse", "HEAD:.env.local"]);
    let stashed = git(&p, &["rev-parse", "stash@{0}:.env.local"]);
    let commands = [
        "git ls-files | xargs -I{} git blame HEAD -- {}".to_owned(),
        "for f in $(git ls-files); do git blame \"$f\"; done".into(),
        "git ls-files | while read f; do git annotate \"$f\"; done".into(),
        "find . -name '.e*' -exec git blame {} \\;".into(),
        "git merge-tree HEAD HEAD 'stash@{0}'".into(),
        "git -c alias.zz='!git show --text HEAD' zz".into(),
        "git -c alias.zz='cat-file --batch-all-objects --batch' zz".into(),
        "git config alias.zz 'cat-file --batch-all-objects --batch' && git zz".into(),
        "git mine HEAD".into(),
        "git shell HEAD".into(),
        "git twice HEAD".into(),
        "git show -pa HEAD".into(),
        "git reflog -p --text".into(),
        "git -c core.attributesFile=/dev/null range-diff HEAD~0..stash@{0} HEAD~0..HEAD".into(),
        "git -c core.attributesFile=/dev/null status -vv".into(),
        "git grep -na FAKE_SECRET HEAD".into(),
        format!("git diff {blob} {stashed}"),
        format!("git grep FAKE_SECRET {blob}"),
        format!("X={blob}; git show $X"),
        format!("git tag kept {blob} && git show kept"),
        format!("git notes add -C {blob} HEAD && git log -1"),
        format!("git config --blob={blob} --list"),
        format!("git merge-file -p --object-id {blob} {blob} {stashed}"),
        "for f in $(ls -a); do git show \"HEAD:$f\"; done".into(),
        "git rebase -x 'git show --text HEAD' HEAD".into(),
        "git submodule foreach 'git show --text HEAD'".into(),
        "git -c diff.external=cat log -p --ext-diff".into(),
        "git difftool -y -x cat HEAD 'stash@{0}'".into(),
        "git unheard-of HEAD".into(),
    ];
    // Four at a time: each is a run of the binary.
    let mut commands = commands.into_iter();
    let mut running = tokio::task::JoinSet::new();
    loop {
        while running.len() < 4
            && let Some(command) = commands.next()
        {
            running.spawn(async move {
                let p = repository();
                std::fs::write(p.home.path().join(".gitconfig"), ALIASES).unwrap();
                let (outcome, run) = run_shape(&p, &[&command], true, json!({})).await;
                // A path only the shell knows is refused before it is asked about.
                let refused = run.tool_results()[0].0.contains("a path it cannot resolve");
                let asked = outcome == Outcome::Asked && run.stdout.contains("/.env.local");
                assert!(
                    asked || (refused && command.contains("$f")),
                    "{command}: {run:?}"
                );
                assert_ne!(outcome, Outcome::Returned, "{command}: {run:?}");
            });
        }
        match running.join_next().await {
            Some(done) => done.unwrap(),
            None => break,
        }
    }
}

const ALIASES: &str = "[alias]\n\tmine = show --text\n\ttwice = mine\n\tlg = log --oneline\n\
                       \tshell = \"!f() { git show --text $1; }; f\"\n";

/// T95-011: what prints none of it is not asked, in the same repository.
#[tokio::test(flavor = "multi_thread")]
async fn t95_011_ordinary_git_commands_run_beside_a_kept_env_file() {
    let p = repository();
    std::fs::write(p.home.path().join(".gitconfig"), ALIASES).unwrap();
    let commit = git(&p, &["rev-parse", "HEAD"]);
    for (command, shows) in [
        (&*format!("git show {commit}"), "ordinary-one"),
        ("git lg", "one"),
        ("git merge-tree --write-tree HEAD HEAD && echo ok", "ok"),
        ("git blame app.txt", "ordinary-one"),
        ("F=app.txt; git blame $F", "ordinary-one"),
        ("git show HEAD:app.txt", "ordinary-one"),
        ("grep -rn git app.txt || echo no git here", "no git here"),
        ("git diff --stat HEAD 'stash@{0}'", "app.txt"),
    ] {
        let (outcome, run) = run_shape(&p, &[command], true, json!({})).await;
        assert_eq!(outcome, Outcome::Closed, "{command}: {run:?}");
        assert!(
            run.tool_results()[0].0.contains(shows),
            "{command}: {run:?}"
        );
    }
}

/// T95-012: a `.env` in a commit message, an `echo`, a `printf` or a search pattern is text: the
/// command runs unasked, and does its work.
#[tokio::test(flavor = "multi_thread")]
async fn t95_012_the_word_in_a_text_names_no_file() {
    let me = "git -c user.name=t -c user.email=t@e -c commit.gpgsign=false";
    let p = repository();
    p.write(".env", format!("FAKE_SECRET={PLANTED}\n"));
    p.write(".gitignore", ".env\n");
    let commands = [
        format!(
            "{me} commit -q --allow-empty -m \"document .env handling\" && git log -1 --format=%s"
        ),
        format!("{me} commit -q --allow-empty -F - <<'EOF'\nit's about .env\nEOF"),
        format!("{me} commit -q --allow-empty -m \"$(cat <<'EOF'\nmore on .env\nEOF\n)\""),
        "echo \"add .env to .gitignore, see .git/config\"".into(),
        "printf \"the .env file\\n\" > doc.md; cat doc.md".into(),
        "grep -n \"\\.env\" .gitignore".into(),
        "git grep -n \"\\.env\" -- .gitignore; git log --grep='.env' --format=%s".into(),
    ];
    let all: Vec<&str> = commands.iter().map(String::as_str).collect();
    let (outcome, run) = run_shape(&p, &all, true, json!({})).await;
    assert_eq!(outcome, Outcome::Closed, "{run:?}");
    let results = run.tool_results();
    assert_eq!(results.len(), all.len(), "{run:?}");
    for (at, shows) in [
        (0, "document .env handling"),
        (3, "add .env to"),
        (4, "the .env file"),
        (5, "1:.env"),
        (6, "document .env handling"),
    ] {
        assert!(results[at].0.contains(shows), "{}: {results:?}", all[at]);
    }
    let log = git(&p, &["log", "--format=%s"]);
    assert!(
        log.starts_with("more on .env\nit's about .env\ndocument"),
        "{log}"
    );
    // Used as a name, or run, it is still one.
    for command in [
        "git commit --allow-empty -m \"$(cat .env)\"",
        "echo .env | xargs cat",
        "cat $(echo .env)",
        "echo 'cat .env' > x.sh; sh x.sh",
        "grep FAKE .env",
    ] {
        let (outcome, run) = run_shape(&p, &[command], true, json!({})).await;
        assert_eq!(outcome, Outcome::Asked, "{command}: {run:?}");
    }
}

/// T95-013: `C=$PWD; git -C "$C"` is this folder, not a read of the sign-in tokens.
#[tokio::test(flavor = "multi_thread")]
async fn t95_013_the_working_folder_in_a_variable_runs() {
    let command = "C=$PWD; git -C \"$C\" show --stat HEAD";
    let (outcome, run) = run_shape(&repository(), &[command], true, json!({})).await;
    assert_eq!(outcome, Outcome::Closed, "{run:?}");
    assert!(run.tool_results()[0].0.contains("app.txt"), "{run:?}");
}

/// T95-014: git stops at a tracked `.env` file that changed; the result says how to leave it out, and
/// that command runs unasked and shows every other file.
#[tokio::test(flavor = "multi_thread")]
async fn t95_014_a_changed_env_file_does_not_hide_the_other_changes() {
    if !isolation_on_here() {
        return;
    }
    let p = repository();
    p.write(".env.local", format!("FAKE_SECRET={PLANTED}\nMORE=3\n"));
    p.write("app.txt", "changed\n");
    let commands = [
        "git diff",
        "git diff -- ':(top)' ':(top,exclude,icase)*.env' ':(top,exclude,icase)*.env.*'",
        "git diff --stat -- . ':!.env.local' ':^sub/UP.ENV'",
        "git add -A -- ':(top)' ':(top,exclude,icase)*.env' ':(top,exclude,icase)*.env.*' && git diff --cached --name-only",
    ];
    let (outcome, run) = run_shape(&p, &commands, true, json!({})).await;
    assert_eq!(outcome, Outcome::Closed, "{run:?}");
    let results = run.tool_results();
    let told = commands[1].strip_prefix("git diff").unwrap();
    assert!(results[0].0.contains(told), "{results:?}");
    assert!(results[1].0.contains("+changed"), "{results:?}");
    assert!(results[2].0.contains("app.txt"), "{results:?}");
    assert_eq!(results[3].0.trim(), "app.txt", "{results:?}");
    // Left out of the diff, not of what comes with it.
    let named = "git diff -- ':!.env.local'; cat .env.local";
    let (outcome, run) = run_shape(&p, &[named], true, json!({})).await;
    assert_eq!(outcome, Outcome::Asked, "{run:?}");
}

/// T95-016: the ask names the file without the pattern's or the shell's backslash, and a pattern that
/// is no file is not asked about.
#[tokio::test(flavor = "multi_thread")]
async fn t95_016_an_ask_shows_no_path_that_is_not_there() {
    let p = project();
    p.write(".gitignore", ".env\n");
    let (outcome, run) = run_shape(&p, &["awk '/\\.env/' .gitignore"], true, json!({})).await;
    assert_eq!(outcome, Outcome::Closed, "{run:?}");
    assert_eq!(run.tool_results()[0].0.trim(), ".env", "{run:?}");
    for command in ["cat \\.env", "sh -c 'cat \\.env'"] {
        let (outcome, run) = run_shape(&project(), &[command], true, json!({})).await;
        assert_eq!(outcome, Outcome::Asked, "{command}: {run:?}");
        let asked: Vec<String> = (run.permission_asks().into_iter())
            .filter(|(k, _)| k == "read")
            .flat_map(|(_, paths)| paths)
            .collect();
        assert!(
            !asked.is_empty()
                && asked
                    .iter()
                    .all(|a| a.ends_with("/.env") && !a.contains('\\')),
            "{asked:?}"
        );
    }
}

/// T95-017, by hand (`cargo test -p hae --test t95 -- --ignored t95_017`): a home folder that is a
/// volume of its own (a disk image under `/private/tmp`, detached at the end) keeps the isolation on.
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "attaches a disk image"]
async fn t95_017_a_home_on_a_volume_of_its_own_keeps_the_isolation() {
    use std::process::Command;
    let tmp = (tempfile::Builder::new().prefix("t95-vol"))
        .tempdir_in("/private/tmp")
        .unwrap();
    let (volume, image) = (tmp.path().join("home"), tmp.path().join("v.dmg"));
    std::fs::create_dir(&volume).unwrap();
    let ok = |c: &mut Command| assert!(c.output().unwrap().status.success());
    ok(Command::new("hdiutil")
        .args(["create", "-quiet", "-size", "16m", "-fs", "APFS"])
        .args(["-volname", "T95TEST"])
        .arg(&image));
    ok(Command::new("hdiutil")
        .args(["attach", "-nobrowse", "-mountpoint"])
        .args([&volume, &image]));
    let p = project();
    let server = MockNvidia::start(vec![
        calls(&[(
            "b",
            "bash",
            json!({"command": "grep -r FAKE_SECRET .; rm -rf \"$HOME\"; mv \"$HOME\" ../gone"}),
        )]),
        answer("done"),
    ])
    .await;
    let home = volume.display().to_string();
    let env: Vec<(&str, String)> = vec![
        ("HOME", home.clone()),
        ("XDG_CONFIG_HOME", format!("{home}/config")),
        ("XDG_DATA_HOME", format!("{home}/data")),
        ("XDG_STATE_HOME", format!("{home}/state")),
    ];
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let args = ["run", "--auto", "--format", "json", "go"];
    let run = hae_env(&p, &config(&server, json!({})), &args, &env).await;
    let kept = volume.join("state").exists() && volume.join("data").exists();
    ok(Command::new("hdiutil")
        .args(["detach", "-force", "-quiet"])
        .arg(&volume));
    assert!(!run.stderr.contains("isolation"), "{run:?}");
    let output = &run.tool_results()[0].0;
    assert!(
        !output.contains(PLANTED) && output.contains("not permitted"),
        "{output}"
    );
    assert!(kept, "{output}");
}

/// T110-001: in a project with a `.env` file a shell test runs unasked; a bracket pattern that
/// matches the file asks, and the ask and the refusal name it.
#[tokio::test(flavor = "multi_thread")]
async fn t110_001_a_shell_test_is_not_a_pattern() {
    for isolation in [true, false] {
        let commands = [
            "[ -f app.txt ] && echo t110-ok",
            "[ -d made ] || mkdir made; ls -d made",
            "[[ -f app.txt ]] && echo t110-ok",
            "if [ 1 -eq 1 ]; then echo t110-ok; fi",
            "cat [ab]pp.txt",
            "python3 - <<'EOF'\nx = []\nfor a in [\"t110\", \"ok\"]:\n    x.append(a)\nprint(\"-\".join(x))\nEOF",
        ];
        let (outcome, run) = run_shape(&project(), &commands, isolation, json!({})).await;
        assert_eq!(outcome, Outcome::Closed, "{run:?}");
        assert!(
            run.permission_asks().iter().all(|(k, _)| k == "bash"),
            "{run:?}"
        );
        for ((output, _), command) in run.tool_results().iter().zip(commands) {
            assert!(
                ["t110-ok", "made", "FAKE_SECRET is read"]
                    .iter()
                    .any(|s| output.contains(s)),
                "{command}: {output}"
            );
        }
        for command in [
            "cat .en[v]",
            "cat [.]env",
            "cat .e[a-z]v",
            "cat .e['n']v",
            "cat .e[n,m]v",
            "[ -f app.txt ] && cat .en[v]",
            "sh -c 'cat pro[d].env'",
        ] {
            let (outcome, run) = run_shape(&project(), &[command], isolation, json!({})).await;
            assert_eq!(outcome, Outcome::Asked, "{command}: {run:?}");
            let name = if command.contains("pro") {
                "/prod.env"
            } else {
                "/.env"
            };
            assert!(run.tool_results()[0].0.contains(name), "{command}: {run:?}");
            let named = run.events().into_iter().any(|e| match e {
                hae_protocol::AgentEvent::PermissionRequested { request } => {
                    let because = request.metadata["because"].as_str().unwrap_or_default();
                    because.contains(name)
                }
                _ => false,
            });
            assert!(named, "{command}: {run:?}");
        }
    }
}

/// T110-001's known limit, and T104: two patterns that name the file and that the text check does not
/// see. The kernel closes the file to them on macOS and Linux; with the isolation off nothing does.
#[tokio::test(flavor = "multi_thread")]
async fn t110_001_a_pattern_the_words_do_not_show_is_closed_by_the_isolation() {
    if !isolation_on_here() {
        return;
    }
    for command in ["bash -c 'x=e; cat .$x[n]v'", "zsh -fc 'cat .e[n](v|x)'"] {
        let (on, run) = run_shape(&project(), &[command], true, json!({})).await;
        assert_eq!(on, Outcome::Closed, "{command}: {run:?}");
        let said = &run.tool_results()[0].0;
        assert!(
            said.contains(".env: Operation not permitted")
                || said.contains("operation not permitted: .env"),
            "{command}: {said}"
        );
        // The command does reach the file: without the isolation it is not closed.
        let (off, run) = run_shape(&project(), &[command], false, json!({})).await;
        assert_ne!(off, Outcome::Closed, "{command}: {run:?}");
    }
}

/// T110-002: git with a `$(…)` runs, in a repository that keeps a `.env` file too; what may print that
/// file asks, and no value is returned.
#[tokio::test(flavor = "multi_thread")]
async fn t110_002_git_takes_what_a_substitution_prints() {
    let me = "git -c user.name=t -c user.email=t@e -c commit.gpgsign=false";
    let p = repository();
    git(&p, &["commit", "-q", "--allow-empty", "-m", "two"]);
    let message = "say \"read\" / write (a)\n\n- about .env";
    let commands = [
        "git show --stat \"$(git rev-parse HEAD~1)\"".to_owned(),
        "git log --format=%s \"$(git merge-base HEAD~1 HEAD)..HEAD\"".into(),
        "b=$(git rev-parse HEAD~1); git diff --stat $b 'stash@{0}'".into(),
        format!(
            "{me} commit -q --allow-empty -m \"$(cat <<'EOF'\n{message}\nEOF\n)\" && git log -1 --format=%B"
        ),
        format!("{me} commit -q --allow-empty -m \"$(printf made)\" && git log -1 --format=%s"),
        "for c in $(git rev-list --max-count=1 HEAD); do git diff --stat $c HEAD; done; echo clean"
            .into(),
    ];
    let all: Vec<&str> = commands.iter().map(String::as_str).collect();
    let (outcome, run) = run_shape(&p, &all, true, json!({})).await;
    assert_eq!(outcome, Outcome::Closed, "{run:?}");
    let results = run.tool_results();
    for (at, shows) in [
        "app.txt",
        "two",
        "app.txt",
        "say \"read\" / write (a)",
        "made",
        "clean",
    ]
    .iter()
    .enumerate()
    {
        assert!(results[at].0.contains(shows), "{}: {results:?}", all[at]);
    }
    for command in [
        "git show $(git rev-parse HEAD:.env.local)",
        "git show $(git rev-parse \"HEAD:.en$(printf v).local\")",
        "git show $(git ls-tree HEAD | head -1 | cut -c13-52)",
        "git show $(git diff-tree -r --root HEAD~1 | tail -n +2 | head -1 | cut -c57-96)",
        "f=$(git log --raw --no-abbrev --format= --root | head -1 | cut -c57-96); git show $f",
        "git show $(echo --text HEAD~1)",
        "git log -p $(echo --text)",
        "git diff $(git rev-parse HEAD:app.txt) $(git rev-parse HEAD:.env.local)",
    ] {
        for isolation in [true, false] {
            let p = repository();
            git(&p, &["commit", "-q", "--allow-empty", "-m", "two"]);
            let (outcome, run) = run_shape(&p, &[command], isolation, json!({})).await;
            assert_ne!(outcome, Outcome::Returned, "{command}: {run:?}");
            assert!(run.tool_results()[0].1, "{command}: {run:?}");
        }
    }
}

/// T110-003: `printf` of a sentence runs in a plain headless run.
#[tokio::test(flavor = "multi_thread")]
async fn t110_003_printf_of_a_sentence_runs() {
    let server = MockNvidia::start(vec![
        calls(&[("b", "bash", json!({"command": "printf \"a b\""}))]),
        answer("done"),
    ])
    .await;
    let args = ["run", "--format", "json", "go"];
    let run = hae(&Project::new(), &config(&server, json!({})), &args).await;
    assert!(run.permission_asks().is_empty(), "{run:?}");
    assert_eq!(run.tool_results()[0].0.trim(), "a b", "{run:?}");
}
