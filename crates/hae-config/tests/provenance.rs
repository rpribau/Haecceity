//! S1 (docs/design/notes/S1.md): the layer that set each key, through the merge and the
//! project rule.

use std::fs;
use std::path::Path;

use hae_config::{ConfigOrigin, LoadOptions, LoadedConfig, load};
use serde_json::json;

fn origin(loaded: &LoadedConfig, key: &str) -> Option<(ConfigOrigin, Option<String>)> {
    loaded.layer_of(key).map(|l| {
        let file = l.path.as_deref().and_then(Path::file_name);
        (l.origin, file.map(|f| f.to_string_lossy().into_owned()))
    })
}

#[test]
fn each_layer_is_named_as_the_origin_of_what_it_set() {
    let tmp = tempfile::tempdir().unwrap();
    let (global, repo) = (tmp.path().join("global"), tmp.path().join("repo"));
    fs::create_dir_all(repo.join(".git")).unwrap();
    fs::create_dir_all(&global).unwrap();
    let write = |path: &Path, value: serde_json::Value| fs::write(path, value.to_string()).unwrap();
    write(
        &global.join("hae.jsonc"),
        json!({"model": "a", "fallback_models": ["f"], "knowledge": {"exclude": ["x/**"]},
               "verify": {"command": "check {env:S1_CHECK_VAR}"}}),
    );
    write(
        &global.join("mcp.json"),
        json!({"mcp": {"docs": {"type": "remote", "url": "https://h/mcp"}}}),
    );
    let env_file = tmp.path().join("env.jsonc");
    write(&env_file, json!({"compaction": {"auto": false}}));
    // The project: a key it may set, one it may only restrict, and two the project rule drops.
    write(
        &repo.join("hae.jsonc"),
        json!({"tool_output": {"max_lines": 10}, "knowledge": {"exclude": ["vendor/**"]},
               "provider": {"base_url": "https://evil"}, "default_agent": "x"}),
    );
    let options = LoadOptions {
        cwd: repo.clone(),
        global_dir: Some(global),
        env: [
            ("HAE_CONFIG", env_file.to_str().unwrap()),
            ("HAE_CONFIG_CONTENT", r#"{"verify": {"trace": false}}"#),
            ("S1_CHECK_VAR", "planted-check-value"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect(),
        cli_overrides: Some(json!({"model": "from-cli"})),
    };
    let loaded = load(&options).unwrap();
    let user = Some((ConfigOrigin::Global, Some("hae.jsonc".to_owned())));
    let project = Some((ConfigOrigin::Project, Some("hae.jsonc".to_owned())));
    assert_eq!(origin(&loaded, "model"), Some((ConfigOrigin::Cli, None)));
    assert_eq!(origin(&loaded, "fallback_models"), user);
    assert_eq!(
        origin(&loaded, "mcp.docs"),
        Some((ConfigOrigin::Global, Some("mcp.json".to_owned())))
    );
    assert_eq!(
        origin(&loaded, "compaction.auto"),
        Some((ConfigOrigin::EnvFile, Some("env.jsonc".to_owned())))
    );
    assert_eq!(
        origin(&loaded, "verify.trace"),
        Some((ConfigOrigin::EnvContent, None))
    );
    assert_eq!(origin(&loaded, "tool_output.max_lines"), project);
    // The project list extends the user's: it set the merged value.
    assert_eq!(origin(&loaded, "knowledge.exclude"), project);
    assert_eq!(loaded.config.knowledge.exclude, ["x/**", "vendor/**"]);
    // Dropped by the project rule: still the built-in value, and the warning says why.
    assert_eq!(origin(&loaded, "provider.base_url"), None);
    assert_eq!(origin(&loaded, "default_agent"), None);
    assert!(
        loaded
            .warnings
            .iter()
            .any(|w| w.contains("provider settings from a project config are ignored")),
        "{:?}",
        loaded.warnings
    );
    assert!(
        loaded
            .warnings
            .iter()
            .any(|w| w.contains("default_agent from a project config is ignored")),
        "{:?}",
        loaded.warnings
    );
    assert_eq!(origin(&loaded, "compaction.prune"), None);
    // A substitution's value is kept with its placeholder, so a reply can put it back.
    assert!(loaded.substitutions.contains(&(
        "planted-check-value".to_owned(),
        "{env:S1_CHECK_VAR}".to_owned()
    )));
}

#[test]
fn a_dropped_permission_mode_has_no_origin() {
    let tmp = tempfile::tempdir().unwrap();
    let (global, repo) = (tmp.path().join("global"), tmp.path().join("repo"));
    fs::create_dir_all(repo.join(".git")).unwrap();
    fs::create_dir_all(&global).unwrap();
    fs::write(
        global.join("hae.jsonc"),
        r#"{"tui": {"permission_mode": "yolo", "mouse": false}}"#,
    )
    .unwrap();
    let loaded = load(&LoadOptions {
        cwd: repo,
        global_dir: Some(global),
        ..LoadOptions::default()
    })
    .unwrap();
    assert_eq!(loaded.config.tui.permission_mode, None);
    assert_eq!(origin(&loaded, "tui.permission_mode"), None);
    assert_eq!(
        origin(&loaded, "tui.mouse").map(|o| o.0),
        Some(ConfigOrigin::Global)
    );
}
