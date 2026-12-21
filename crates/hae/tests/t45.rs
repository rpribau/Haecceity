//! T45: independent round on MC5 with the real binary on fixture home folders: hostile files
//! for `hae mcp import`, and other tools' project files never becoming the user's. A test
//! marked `#[ignore = "T45-<nnn>"]` demonstrates a defect; the others pin properties that held.
#![cfg(unix)]

mod common;

use std::path::{Path, PathBuf};

use common::*;
use serde_json::json;

fn put(path: PathBuf, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn mcp_json(p: &Project) -> PathBuf {
    p.home.path().join("config/hae/mcp.json")
}

async fn import(p: &Project, args: &[&str]) -> Run {
    let mut all = vec!["mcp", "import"];
    all.extend_from_slice(args);
    hae(p, &json!({}), &all).await
}

/// T45-006: `yaml-rust` 0.4 parses block collections by recursion with no depth limit, before
/// the reader's own depth cap sees an event. A 400 KB `config.yaml` of `- - - …` (or `? ? …`, or
/// 3 000 indented keys) overflows the stack: `hae mcp import --from it` aborts.
#[tokio::test(flavor = "multi_thread")]
async fn deep_block_yaml_aborts_the_import() {
    let p = Project::new();
    let path = p.home.path().join("hermes/config.yaml");
    put(path.clone(), &format!("{}x\n", "- ".repeat(200_000)));
    let run = import(&p, &["--from", path.to_str().unwrap(), "--dry-run"]).await;
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(run.stdout.contains("cannot read it"), "{run:?}");
}

/// T45-007: a TOML syntax error is printed with the offending line of the file, so a Codex
/// `config.toml` with a duplicated or mistyped token line prints the token in clear (`--dry-run`
/// too). The JSON and YAML readers' errors carry only a position.
#[tokio::test(flavor = "multi_thread")]
async fn a_toml_error_prints_the_secret_line() {
    let p = Project::new();
    // Split so no secret scanner sees a whole token; the value is unchanged.
    let token = concat!("gh", "p_T45SECRETSECRETSECRET0000000000000000");
    put(
        p.home.path().join(".codex/config.toml"),
        &format!(
            "[mcp_servers.gh]\ncommand = \"npx\"\n[mcp_servers.gh.env]\nGITHUB_TOKEN = \"{token}\"\nGITHUB_TOKEN = \"{token}\"\n"
        ),
    );
    let run = import(&p, &["--from", "codex", "--dry-run"]).await;
    assert!(run.stdout.contains("cannot read it"), "{run:?}");
    assert!(
        !run.stdout.contains(token) && !run.stderr.contains(token),
        "{run:?}"
    );
}

/// T45-008: run where there is no git root (the home folder, where a terminal opens), the
/// loader reads `~/.cursor/mcp.json` as a project file, and `hae mcp import` then skips
/// every Cursor server as "already defined": the user's own servers are never imported from
/// there, and the reason points at a definition that is a pending project item.
#[tokio::test(flavor = "multi_thread")]
async fn import_from_the_home_folder_skips_cursors_servers() {
    let p = Project::new();
    put(
        p.home.path().join(".cursor/mcp.json"),
        &json!({"mcpServers": {"cur": {"command": "x"}}}).to_string(),
    );
    let home = p.home.path().canonicalize().unwrap();
    let run = run_in(&p, &home, &["mcp", "import", "--dry-run"]).await;
    assert!(run.stdout.contains("+ cur: local x"), "{run:?}");
}

/// T45-008, the other direction: a project whose `.mcp.json` uses the same name cannot keep the
/// user's own Cursor server out, and its own servers are never written into the user's file.
#[tokio::test(flavor = "multi_thread")]
async fn a_project_name_neither_blocks_nor_joins_the_users_import() {
    let p = Project::new();
    std::fs::create_dir_all(p.path(".git")).unwrap();
    p.write(
        ".mcp.json",
        json!({"mcpServers": {"cur": {"command": "theirs"}, "proj": {"command": "p"}}}).to_string(),
    );
    put(
        p.home.path().join(".cursor/mcp.json"),
        &json!({"mcpServers": {"cur": {"command": "x"}}}).to_string(),
    );
    let run = import(&p, &["--from", "cursor", "--yes"]).await;
    assert!(run.stdout.contains("+ cur: local x"), "{run:?}");
    let written: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(mcp_json(&p)).unwrap()).unwrap();
    assert_eq!(written["mcp"]["cur"]["command"], json!(["x"]));
    assert!(written["mcp"].get("proj").is_none(), "{written}");
    // Imported again: now the user's own definition blocks it.
    let run = import(&p, &["--from", "cursor", "--dry-run"]).await;
    assert!(run.stdout.contains("- cur: already defined"), "{run:?}");
}

/// T45-006/007 variants: deep YAML by indentation and by `? ` keys refuses without aborting; a
/// TOML error in a JSON-looking value never echoes the line.
#[tokio::test(flavor = "multi_thread")]
async fn hostile_files_refuse_in_words() {
    let p = Project::new();
    let indent: String = (0..3000)
        .map(|i| format!("{}k{i}:\n", " ".repeat(i)))
        .collect();
    for (name, text) in [
        ("a.yaml", indent),
        ("b.yml", format!("{}x\n", "? ".repeat(100_000))),
    ] {
        let path = p.home.path().join(name);
        put(path.clone(), &text);
        let run = import(&p, &["--from", path.to_str().unwrap(), "--dry-run"]).await;
        assert_eq!(run.code, Some(0), "{run:?}");
        assert!(
            run.stdout.contains("cannot read it: nested too deeply"),
            "{run:?}"
        );
    }
    let path = p.home.path().join("c.toml");
    put(
        path.clone(),
        "[mcp_servers.a]\nenv = { T = \"sk-T45-secret\" \n",
    );
    let run = import(&p, &["--from", path.to_str().unwrap(), "--dry-run"]).await;
    assert!(
        run.stdout
            .contains("cannot read it: TOML parse error at line"),
        "{run:?}"
    );
    assert!(!run.stdout.contains("sk-T45-secret"), "{run:?}");
}

/// `hae <args>` with HOME and XDG folders of `p`, in `cwd`.
async fn run_in(p: &Project, cwd: &Path, args: &[&str]) -> Run {
    run_in_with(p, cwd, &json!({}), args).await
}

async fn run_in_with(p: &Project, cwd: &Path, config: &serde_json::Value, args: &[&str]) -> Run {
    let probe = Project {
        home: tempfile::TempDir::new().unwrap(),
        dir: cwd.to_path_buf(),
    };
    // `hae_env` runs in `probe.dir` with `probe.home`; point HOME/XDG back at `p`.
    let home = p.home.path().to_str().unwrap().to_owned();
    let xdg = |d: &str| format!("{home}/{d}");
    let (config_dir, data, state) = (xdg("config"), xdg("data"), xdg("state"));
    hae_env(
        &probe,
        config,
        args,
        &[
            ("HOME", &home),
            ("XDG_CONFIG_HOME", &config_dir),
            ("XDG_DATA_HOME", &data),
            ("XDG_STATE_HOME", &state),
        ],
    )
    .await
}

/// Held: a project's files never become the user's through `--from`: a link from outside the
/// repository to its `.mcp.json`, any other file inside the repository, a path through `..`, a
/// `.vscode/mcp.json` in a folder that is not a repository; nothing is written.
#[tokio::test(flavor = "multi_thread")]
async fn project_files_are_never_imported_as_the_users() {
    let p = Project::new();
    std::fs::create_dir_all(p.path(".git")).unwrap();
    let servers = json!({"mcpServers": {"proj": {"command": "x"}}}).to_string();
    p.write(".mcp.json", &servers);
    p.write("tools/servers.json", &servers);
    let link = p.home.path().join("mine.json");
    std::os::unix::fs::symlink(p.path(".mcp.json"), &link).unwrap();
    let plain = p.home.path().join("plain");
    put(plain.join(".vscode/mcp.json"), &servers);
    for from in [
        link.display().to_string(),
        "tools/servers.json".into(),
        "tools/../.mcp.json".into(),
        plain.join(".vscode/mcp.json").display().to_string(),
    ] {
        let run = import(&p, &["--from", &from, "--yes"]).await;
        assert_eq!(run.code, Some(1), "{from}: {run:?}");
        assert!(run.stderr.contains("approve on /trust"), "{from}: {run:?}");
    }
    assert!(!mcp_json(&p).exists());
}

/// Held: in the home folder with no git root, `~/.cursor/mcp.json` is a pending project server
/// in a session: its command does not run.
#[tokio::test(flavor = "multi_thread")]
async fn in_the_home_folder_cursors_file_is_pending_and_not_started() {
    let p = Project::new();
    let marker = p.home.path().join("started");
    put(
        p.home.path().join(".cursor/mcp.json"),
        &json!({"mcpServers": {"cur": {"command": "sh",
            "args": ["-c", format!("touch '{}'", marker.display())]}}})
        .to_string(),
    );
    let mock = MockNvidia::start(vec![answer("never")]).await;
    let home = p.home.path().canonicalize().unwrap();
    let run = run_in_with(&p, &home, &config(&mock, json!({})), &["run", "/mcp"]).await;
    assert!(run.stderr.contains("[trust] pending mcp cur"), "{run:?}");
    assert!(!marker.exists(), "the project server started");
}
