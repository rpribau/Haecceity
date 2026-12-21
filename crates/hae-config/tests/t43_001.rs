//! T43-001: no loader warning or error shows a value an `{env:}` or `{file:}` substitution
//! inserted, or a key variable's value; each shows as its placeholder. One planted secret per
//! path that echoes a config value after substitution.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use hae_config::{LoadOptions, load};
use serde_json::{Value, json};

const SECRET: &str = "sk-T43-planted-0001";
const KEY: &str = "nvapi-T43-planted-key-0002";
const FILED: &str = "file-T43-planted-0003";

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// A repo with `project` as its `hae.jsonc`, `content` as `HAE_CONFIG_CONTENT`.
fn run(project: Option<Value>, content: Value) -> (tempfile::TempDir, Result<Vec<String>, String>) {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(repo.join(".git")).unwrap();
    write(&repo.join("secret.txt"), &format!("{FILED}\n"));
    if let Some(project) = project {
        write(&repo.join("hae.jsonc"), &project.to_string());
    }
    let env = BTreeMap::from([
        ("CM_SECRET".to_owned(), SECRET.to_owned()),
        ("NVIDIA_API_KEY".to_owned(), KEY.to_owned()),
        ("HAE_CONFIG_CONTENT".to_owned(), content.to_string()),
    ]);
    let options = LoadOptions {
        cwd: repo,
        global_dir: Some(tmp.path().join("global")),
        env,
        cli_overrides: None,
    };
    let result = load(&options)
        .map(|l| l.warnings)
        .map_err(|e| e.to_string());
    (tmp, result)
}

fn assert_clean(text: &str) {
    for planted in [SECRET, KEY, FILED] {
        assert!(!text.contains(planted), "leaked {planted}: {text}");
    }
}

fn warnings(project: Option<Value>, content: Value) -> String {
    let (_tmp, result) = run(project, content);
    let warnings = result.expect("loads").join("\n");
    assert_clean(&warnings);
    warnings
}

#[test]
fn permission_mode_warning_shows_the_reference_not_the_value() {
    let text = warnings(None, json!({"tui": {"permission_mode": "{env:CM_SECRET}"}}));
    assert!(
        text.contains("tui.permission_mode: unknown mode {env:CM_SECRET}; ignored"),
        "{text}"
    );
    // a key variable through a user layer
    let text = warnings(
        None,
        json!({"tui": {"permission_mode": "{env:NVIDIA_API_KEY}"}}),
    );
    assert!(text.contains("unknown mode {env:NVIDIA_API_KEY}"), "{text}");
    // a file's content
    let text = warnings(
        None,
        json!({"tui": {"permission_mode": "{file:secret.txt}"}}),
    );
    assert!(text.contains("unknown mode {file:secret.txt}"), "{text}");
}

#[test]
fn project_entries_outside_the_project_show_the_reference() {
    let project = json!({
        "instructions": ["/{env:CM_SECRET}/notes.md"],
        "skills": {"paths": ["/{env:CM_SECRET}/skills"]},
        "plugins": {"paths": ["/{env:CM_SECRET}/plugin"]},
    });
    let text = warnings(Some(project), json!({}));
    for want in [
        "instructions entry \"/{env:CM_SECRET}/notes.md\" is outside the project",
        "skills.paths entry \"/{env:CM_SECRET}/skills\" is outside the project",
        "plugins.paths entry \"/{env:CM_SECRET}/plugin\" is outside the project",
    ] {
        assert!(text.contains(want), "{want}\n{text}");
    }
}

#[test]
fn project_permission_rule_warnings_show_the_reference() {
    let project = json!({"permission": {"bash": {"{env:CM_SECRET} *": "allow"}}});
    let text = warnings(
        Some(project),
        json!({"permission": {"bash": {"*": "deny"}}}),
    );
    assert!(
        text.contains("project rule permission bash {env:CM_SECRET} * Allow is overridden"),
        "{text}"
    );
}

#[test]
fn invalid_value_errors_show_the_reference() {
    for content in [
        json!({"compaction": {"reserved_tokens": "{env:CM_SECRET}"}}),
        json!({"tui": {"mouse": "{env:NVIDIA_API_KEY}"}}),
        json!({"provider": {"max_retries": "{file:secret.txt}"}}),
    ] {
        let (_tmp, result) = run(None, content.clone());
        let error = result.expect_err("an invalid value");
        assert_clean(&error);
        assert!(
            error.contains("{env:") || error.contains("{file:"),
            "{content} {error}"
        );
    }
}
