//! MC5: `hae mcp import` on fixture home directories, end to end: a person with a Claude
//! Code and a Cursor setup runs one command, sees the list, confirms, and the servers are in
//! `/mcp`; a project's `.mcp.json` is a pending trust item.
#![cfg(unix)]

mod common;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use common::*;
use serde_json::json;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../hae-config/tests/fixtures/import")
        .join(name)
}

fn mcp_json(p: &Project) -> PathBuf {
    p.home.path().join("config/hae/mcp.json")
}

fn put(path: PathBuf, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

async fn import(p: &Project, args: &[&str]) -> Run {
    let mut all = vec!["mcp", "import"];
    all.extend_from_slice(args);
    hae(p, &json!({}), &all).await
}

/// `hae mcp import` answering the question with `answer` on stdin.
fn import_answering(p: &Project, answer: &str) -> (i32, String, String) {
    let mut child = Command::new(BIN)
        .args(["mcp", "import"])
        .current_dir(&p.dir)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("HOME", p.home.path())
        .env("XDG_CONFIG_HOME", p.home.path().join("config"))
        .env("XDG_DATA_HOME", p.home.path().join("data"))
        .env("XDG_STATE_HOME", p.home.path().join("state"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(answer.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn claude_code_and_cursor_setup_imported_in_one_command() {
    let p = Project::new();
    let server = mcp_fixture().display().to_string();
    put(
        p.home.path().join(".claude.json"),
        &json!({"mcpServers": {"docs": {"type": "stdio", "command": server,
            "env": {"DOCS_TOKEN": "${DOCS_TOKEN}"}}}})
        .to_string(),
    );
    put(
        p.home.path().join(".cursor/mcp.json"),
        &json!({"mcpServers": {"remote-docs": {"url": "http://127.0.0.1:9/mcp",
            "headers": {"Authorization": "Bearer ${env:REMOTE_TOKEN}"}}}})
        .to_string(),
    );

    let run = import(&p, &["--dry-run"]).await;
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(
        run.stdout.contains(".claude.json (claude-code):"),
        "{run:?}"
    );
    assert!(run.stdout.contains("  + docs: local "), "{run:?}");
    assert!(run.stdout.contains(".cursor/mcp.json (cursor):"), "{run:?}");
    assert!(
        run.stdout
            .contains("  + remote-docs: remote http://127.0.0.1:9"),
        "{run:?}"
    );
    assert!(
        run.stdout.contains("dry run: 2 server(s) would be added"),
        "{run:?}"
    );
    assert!(!mcp_json(&p).exists());

    // No answer (stdin closed) writes nothing.
    let run = import(&p, &[]).await;
    assert!(run.stdout.contains("nothing written"), "{run:?}");
    assert!(!mcp_json(&p).exists());

    let (code, stdout, stderr) = import_answering(&p, "y\n");
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(stderr.contains("add 2 server(s) to "), "{stderr}");
    assert!(stdout.contains("added docs, remote-docs to "), "{stdout}");
    let written: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(mcp_json(&p)).unwrap()).unwrap();
    assert_eq!(
        written["mcp"]["docs"],
        json!({"type": "local", "command": [server], "environment": {"DOCS_TOKEN": "{env:DOCS_TOKEN}"}})
    );
    assert_eq!(
        written["mcp"]["remote-docs"]["headers"]["Authorization"],
        "Bearer {env:REMOTE_TOKEN}"
    );
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(mcp_json(&p))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    // The user's hae.jsonc is never created or written.
    assert!(!p.home.path().join("config/hae/hae.jsonc").exists());

    // Imported again: already defined, nothing to do.
    let run = import(&p, &["--yes"]).await;
    assert!(run.stdout.contains("  - docs: already defined"), "{run:?}");
    assert!(run.stdout.contains("nothing to import"), "{run:?}");

    // T54B: in a session `/mcp` lists them, pending until the person approves each (anything
    // can write `mcp.json`); a rule in a layer the person controls approves, and the local one
    // connects.
    let mock = MockNvidia::start(vec![answer("never")]).await;
    let run = hae(&p, &config(&mock, json!({})), &["run", "/mcp"]).await;
    assert!(run.stdout.contains("docs (local): not started"), "{run:?}");
    // T99-010: it is in the person's own file already
    assert!(
        run.stderr.contains(
            "[trust] pending mcp docs (approve it in the TUI: /trust, or with a permission rule"
        ),
        "{run:?}"
    );
    let mock = MockNvidia::start(vec![answer("never")]).await;
    let rule =
        json!({"permission": {"mcp_project_server": {"docs": "allow", "remote-docs": "allow"}}});
    let run = hae(&p, &config(&mock, rule), &["run", "/mcp"]).await;
    assert!(run.stdout.contains("docs (local): connected"), "{run:?}");
    assert!(run.stdout.contains("remote-docs (remote)"), "{run:?}");
    assert!(!run.stderr.contains("[trust] pending mcp docs"), "{run:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn secrets_keys_and_escapes_from_claude_desktop() {
    let p = Project::new();
    let desktop = if cfg!(target_os = "macos") {
        "Library/Application Support/Claude/claude_desktop_config.json"
    } else {
        ".config/Claude/claude_desktop_config.json"
    };
    let text = std::fs::read_to_string(fixture("claude_desktop_config.json")).unwrap();
    put(p.home.path().join(desktop), &text);

    let run = import(&p, &["--from", "claude-desktop", "--yes"]).await;
    assert_eq!(run.code, Some(0), "{run:?}");
    // A secret in clear is refused by name, never shown.
    assert!(
        run.stdout
            .contains("  - leaky: env API_TOKEN: looks like a secret in clear; not imported"),
        "{run:?}"
    );
    assert!(!run.stdout.contains("sk-fixture"), "{run:?}");
    // The provider key variable is removed, the rest kept.
    assert!(
        run.stdout
            .contains("environment NVIDIA_API_KEY removed: a model provider's API key"),
        "{run:?}"
    );
    // The escape sequence in a name is shown escaped, never raw.
    assert!(!run.stdout.contains('\u{1b}'), "{run:?}");
    assert!(
        run.stdout.contains("renamed from \\u{1b}[31mevil"),
        "{run:?}"
    );
    let written = std::fs::read_to_string(mcp_json(&p)).unwrap();
    assert!(!written.contains("sk-fixture"));
    assert!(!written.contains("NVIDIA_API_KEY"));
    assert!(written.contains("\"MODE\": \"fast\""));

    // --literal copies the secret in clear (0600), and says so.
    let run = import(&p, &["--from", "claude-desktop", "--yes", "--literal"]).await;
    assert!(
        run.stdout
            .contains("env API_TOKEN copied in clear (--literal)"),
        "{run:?}"
    );
    assert!(run.stdout.contains("added leaky to "), "{run:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn every_format_by_name_or_path() {
    let p = Project::new();
    let home = p.home.path();
    let copy = |name: &str, to: &str| {
        put(
            home.join(to),
            &std::fs::read_to_string(fixture(name)).unwrap(),
        );
    };
    copy("codex-config.toml", ".codex/config.toml");
    copy("opencode.jsonc", ".config/opencode/opencode.jsonc");
    copy("hermes-config.yaml", "elsewhere/config.yaml");
    copy("vscode-mcp.json", "elsewhere/vscode.json");

    let run = import(&p, &["--from", "codex", "--dry-run"]).await;
    assert!(run.stdout.contains("  + docs: local npx"), "{run:?}");
    assert!(
        run.stdout
            .contains("  + figma: remote https://mcp.figma.com"),
        "{run:?}"
    );
    let run = import(&p, &["--from", "opencode", "--dry-run"]).await;
    assert!(run.stdout.contains("  + sentry: remote"), "{run:?}");
    assert!(run.stdout.contains("  + local-db: local bun"), "{run:?}");
    // Hermes only by an explicit path; hae never looks in ~/.hermes.
    let run = import(&p, &["--from", "hermes"]).await;
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(
        run.stderr.contains("give the path of Hermes' config.yaml"),
        "{run:?}"
    );
    let yaml = home.join("elsewhere/config.yaml").display().to_string();
    let run = import(&p, &["--from", &yaml, "--dry-run"]).await;
    assert!(run.stdout.contains("  + context7: remote"), "{run:?}");
    assert!(run.stdout.contains("  + fs: local npx"), "{run:?}");
    let vscode = home.join("elsewhere/vscode.json").display().to_string();
    let run = import(&p, &["--from", &vscode, "--dry-run"]).await;
    assert!(run.stdout.contains("set GH_TOKEN"), "{run:?}");
    let run = import(&p, &["--from", "cursor"]).await;
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(run.stderr.contains("cursor: no config found"), "{run:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_projects_mcp_json_is_pending_and_never_imported() {
    let p = Project::new();
    std::fs::create_dir_all(p.path(".git")).unwrap();
    let server = mcp_fixture().display().to_string();
    p.write(
        ".mcp.json",
        json!({"mcpServers": {"proj": {"command": server}}}).to_string(),
    );
    p.write(
        ".cursor/mcp.json",
        json!({"mcpServers": {"cur": {"command": server}}}).to_string(),
    );
    // Not as the user's own: refused, and the import of a named tool does not see it.
    let run = import(&p, &["--from", ".mcp.json"]).await;
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(run.stderr.contains("approve on /trust"), "{run:?}");
    let run = import(&p, &["--from", ".cursor/mcp.json"]).await;
    assert_eq!(run.code, Some(1), "{run:?}");
    let run = import(&p, &["--from", "cursor"]).await;
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(!mcp_json(&p).exists());

    // A session: both are project servers, pending, never started.
    let mock = MockNvidia::start(vec![answer("never")]).await;
    let run = hae(&p, &config(&mock, json!({})), &["run", "/mcp"]).await;
    assert!(
        run.stdout
            .contains("proj (local, project): not started (project server, not approved)"),
        "{run:?}"
    );
    assert!(
        run.stdout.contains("cur (local, project): not started"),
        "{run:?}"
    );
    assert!(run.stderr.contains("[trust] pending mcp proj"), "{run:?}");
    assert!(run.stderr.contains("[trust] pending mcp cur"), "{run:?}");
    // `hae mcp list` names their origin.
    let run = hae(&p, &json!({}), &["mcp", "list"]).await;
    assert!(run.stdout.contains("[project"), "{run:?}");
}
