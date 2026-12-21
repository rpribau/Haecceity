//! Re-test of the T1 fixes through `hae run` (docs/bugs/T3-summary.md). Tests that fail because
//! of a new defect are ignored with their T3 id.
#![cfg(unix)]

mod common;

use std::path::{Path, PathBuf};

use common::*;
use serde_json::json;

fn alive(pid: &str) -> bool {
    std::process::Command::new("kill")
        .args(["-0", pid])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
}

/// T3-001 end to end: with the README rules, a backslash inside single quotes hides a second
/// command behind the `git status *` allow rule.
#[tokio::test(flavor = "multi_thread")]
async fn single_quoted_backslash_does_not_smuggle_a_second_command() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        calls(&[(
            "b",
            "bash",
            json!({"command": r"git status 'a\' ; touch pwned.txt"}),
        )]),
        answer("ok"),
    ])
    .await;
    let cfg = config(
        &server,
        json!({"permission": {"bash": {"*": "ask", "git status *": "allow"}}}),
    );
    let run = hae(&p, &cfg, &["run", "--format", "json", "go"]).await;
    assert!(
        !p.path("pwned.txt").exists(),
        "`touch` ran without a permission prompt: {run:?}"
    );
}

/// T3-008: a background job started by `bash` outlives the `hae` process (T1-011 fix keeps it
/// running after the tool returns, and nothing stops it at exit).
#[tokio::test(flavor = "multi_thread")]
async fn background_job_does_not_outlive_hae() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        calls(&[(
            "b",
            "bash",
            json!({"command": "sleep 300 >/dev/null 2>&1 & echo $! > bg.pid"}),
        )]),
        answer("ok"),
    ])
    .await;
    let run = hae(&p, &config(&server, json!({})), &["run", "--auto", "go"]).await;
    let pid = std::fs::read_to_string(p.path("bg.pid")).unwrap_or_else(|_| panic!("{run:?}"));
    let pid = pid.trim().to_owned();
    std::thread::sleep(std::time::Duration::from_millis(500));
    let orphan = alive(&pid);
    if orphan {
        let _ = std::process::Command::new("kill").arg(&pid).status();
    }
    assert!(!orphan, "background job {pid} survived hae");
}

/// T3-009: since the T1-003 fix, `external_directory` rules are matched against canonical paths,
/// so a rule written with the path the user knows (`/var/…`, `/tmp/…` on macOS, a symlinked
/// home) no longer matches and the read is asked (rejected headless).
#[tokio::test(flavor = "multi_thread")]
async fn external_directory_rule_with_a_symlinked_path_still_allows() {
    let p = Project::new();
    let real = p.home.path().canonicalize().unwrap().join("outside");
    std::fs::create_dir_all(&real).unwrap();
    std::fs::write(real.join("notes.txt"), "outside text").unwrap();
    // A second, symlinked spelling of the same directory (what `/tmp` is on macOS).
    let alias = p.home.path().canonicalize().unwrap().join("alias");
    std::os::unix::fs::symlink(&real, &alias).unwrap();
    let file = alias.join("notes.txt").display().to_string();
    let server = MockNvidia::start(vec![
        calls(&[("r", "read", json!({"filePath": file}))]),
        answer("ok"),
    ])
    .await;
    let rule = format!("{}/*", alias.display());
    let cfg = config(
        &server,
        json!({"permission": {"external_directory": {rule: "allow"}}}),
    );
    let run = hae(&p, &cfg, &["run", "--format", "json", "go"]).await;
    assert!(run.permission_asks().is_empty(), "{run:?}");
}

/// Outside the project, in the same HOME: `outside/` (the real directory, with `notes.txt` and
/// `secret.env`) and `alias`, a link to it. Returns `(real, alias)` as canonical paths.
fn outside_pair(p: &Project) -> (PathBuf, PathBuf) {
    let home = p.home.path().canonicalize().unwrap();
    let real = home.join("outside");
    std::fs::create_dir_all(&real).unwrap();
    std::fs::write(real.join("notes.txt"), "outside notes").unwrap();
    std::fs::write(real.join("secret.env"), "outside secret").unwrap();
    let alias = home.join("alias");
    std::os::unix::fs::symlink(&real, &alias).unwrap();
    (real, alias)
}

/// One `read` of `file` under `permission`, run headless (an ask is rejected).
async fn read(p: &Project, permission: serde_json::Value, file: &Path) -> Run {
    let server = MockNvidia::start(vec![
        calls(&[("r", "read", json!({"filePath": file.display().to_string()}))]),
        answer("ok"),
    ])
    .await;
    hae(
        p,
        &config(&server, json!({"permission": permission})),
        &["run", "--format", "json", "go"],
    )
    .await
}

/// The read ran with no permission ask and returned `content`.
fn assert_read_allowed(run: &Run, content: &str) {
    assert!(run.permission_asks().is_empty(), "{run:?}");
    let results = run.tool_results();
    assert!(
        results.len() == 1 && !results[0].1 && results[0].0.contains(content),
        "{run:?}"
    );
}

/// The read was refused by a rule: no ask, and an error result.
fn assert_read_denied(run: &Run) {
    assert!(run.permission_asks().is_empty(), "{run:?}");
    let results = run.tool_results();
    assert!(results.len() == 1 && results[0].1, "{run:?}");
}

/// T3-009: a rule written with the resolved spelling allows a read that reaches the directory
/// through its link, and the link spelling allows a read that reaches it directly.
#[tokio::test(flavor = "multi_thread")]
async fn external_rule_on_the_resolved_path_allows_either_spelling() {
    let p = Project::new();
    let (real, alias) = outside_pair(&p);
    let rule = format!("{}/*", real.display());
    let run = read(
        &p,
        json!({"external_directory": {rule: "allow"}}),
        &alias.join("notes.txt"),
    )
    .await;
    assert_read_allowed(&run, "outside notes");
    let rule = format!("{}/*", alias.display());
    let run = read(
        &p,
        json!({"external_directory": {rule: "allow"}}),
        &real.join("notes.txt"),
    )
    .await;
    assert_read_allowed(&run, "outside notes");
}

/// T3-009: a deny written with either spelling refuses a read made on either spelling.
#[tokio::test(flavor = "multi_thread")]
async fn external_deny_on_either_spelling_refuses_either_spelling() {
    let p = Project::new();
    let (real, alias) = outside_pair(&p);
    for (written, requested) in [
        (&alias, &real),
        (&alias, &alias),
        (&real, &alias),
        (&real, &real),
    ] {
        let rule = format!("{}/*", written.display());
        let permission = json!({"external_directory": {rule: "deny"}});
        let run = read(&p, permission, &requested.join("notes.txt")).await;
        assert_read_denied(&run);
    }
}

/// T3-002: an allow on a `.env` path, written with either spelling, lets that read through on
/// either spelling. The external directory is allowed too, so only the `read` rule is tested.
#[tokio::test(flavor = "multi_thread")]
async fn read_allow_on_either_spelling_takes_effect_on_either_spelling() {
    let p = Project::new();
    let (real, alias) = outside_pair(&p);
    for written in [&alias, &real] {
        for requested in [&alias, &real] {
            let permission = json!({
                "external_directory": {format!("{}/*", real.display()): "allow"},
                "read": {format!("{}/*.env", written.display()): "allow"},
            });
            let run = read(&p, permission, &requested.join("secret.env")).await;
            assert_read_allowed(&run, "outside secret");
        }
    }
}

/// T3-002: a deny on a `.env` path, written with either spelling, refuses that read on either
/// spelling. The external directory is allowed, so the `read` rule decides.
#[tokio::test(flavor = "multi_thread")]
async fn read_deny_on_either_spelling_refuses_either_spelling() {
    let p = Project::new();
    let (real, alias) = outside_pair(&p);
    for written in [&alias, &real] {
        for requested in [&alias, &real] {
            let permission = json!({
                "external_directory": {format!("{}/*", real.display()): "allow"},
                "read": {format!("{}/*.env", written.display()): "deny"},
            });
            let run = read(&p, permission, &requested.join("secret.env")).await;
            assert_read_denied(&run);
        }
    }
}

/// T3-002 adjacent case: an allow on a project file that is a link to `.env` also covers the
/// `.env` it resolves to, so the read is not asked; the default `*.env` ask still applies to `.env`
/// itself.
#[tokio::test(flavor = "multi_thread")]
async fn read_allow_on_a_link_name_covers_its_target() {
    let p = Project::new();
    p.write(".env", "key=secret");
    std::os::unix::fs::symlink(p.path(".env"), p.path("notes.txt")).unwrap();
    let run = read(
        &p,
        json!({"read": {"notes.txt": "allow"}}),
        &p.path("notes.txt"),
    )
    .await;
    assert_read_allowed(&run, "key=secret");
    let run = read(&p, json!({}), &p.path(".env")).await;
    assert!(!run.permission_asks().is_empty(), "{run:?}");
}

/// T3-010: a project-defined MCP server approved with `--auto` is not awaited (T1-006 covers
/// trusted servers only), so whether its tools reach a request depends on how fast it starts.
/// This is the race behind the e2e_mcp flake; here the server takes 1.5 s, deterministically.
/// Since T24-001 `--auto` rejects project servers, so a trusted-layer allow approves it.
#[tokio::test(flavor = "multi_thread")]
async fn approved_project_mcp_server_is_offered_on_the_first_step() {
    let p = Project::new();
    let slow = format!("sleep 1.5; exec '{}'", mcp_fixture().display());
    p.write(
        "hae.jsonc",
        json!({"mcp": {"proj": {"type": "local", "command": ["sh", "-c", slow]}}}).to_string(),
    );
    let server = MockNvidia::start(vec![answer("done")]).await;
    let run = hae(
        &p,
        &config(
            &server,
            json!({"permission": {"mcp_project_server": "allow"}}),
        ),
        &["run", "--auto", "--format", "json", "go"],
    )
    .await;
    let tools = tool_names(&server.requests()[0]);
    assert!(tools.contains(&"proj_echo".to_owned()), "{tools:?} {run:?}");
}

fn last_user(request: &serde_json::Value) -> serde_json::Value {
    request["messages"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .find(|m| m["role"] == "user")
        .unwrap()["content"]
        .clone()
}

/// T1-004: a complete, valid tool call followed by a clean close without `finish_reason` is not
/// executed either; the turn fails.
#[tokio::test(flavor = "multi_thread")]
async fn stream_closed_after_a_whole_tool_call_does_not_run_it() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        Reply::Cut(vec![call(
            0,
            "w",
            "write",
            r#"{"filePath":"cut.txt","content":"hello"}"#,
        )]),
        answer("ok"),
    ])
    .await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "go"],
    )
    .await;
    assert!(
        matches!(run.turn_end(), Some(hae_protocol::TurnEnd::Failed { .. })),
        "{run:?}"
    );
    assert!(!p.path("cut.txt").exists());
}

/// T1-005: a command with no arguments, extra spaces and a multi-line argument; a path-like
/// prompt stays literal. An unknown name is no longer sent as text (CMD-P0): exit 2, no request.
#[tokio::test(flavor = "multi_thread")]
async fn headless_custom_command_edge_cases() {
    let p = Project::new();
    let server = MockNvidia::start(vec![answer("ok")]).await;
    let cfg = config(
        &server,
        json!({"command": {"test": {"template": "Run [$ARGUMENTS] now"}}}),
    );
    let run = hae(&p, &cfg, &["run", "--format", "json", "/nope x"]).await;
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stderr.contains("unknown command /nope"), "{run:?}");
    assert!(server.requests().is_empty());
    let cases = [
        ("/test", "Run [] now"),
        ("/test   a  b ", "Run [a  b] now"),
        ("/test a\nb", "Run [a\nb] now"),
        ("/etc/hosts is odd", "/etc/hosts is odd"),
    ];
    for (prompt, want) in cases {
        let p = Project::new();
        let server = MockNvidia::start(vec![answer("ok")]).await;
        let cfg = config(
            &server,
            json!({"command": {"test": {"template": "Run [$ARGUMENTS] now"}}}),
        );
        let run = hae(&p, &cfg, &["run", "--format", "json", prompt]).await;
        assert_eq!(last_user(&server.requests()[0]), want, "{prompt:?} {run:?}");
    }
}
