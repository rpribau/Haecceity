//! The rename (`hae_config::legacy`): a project's old `.sentinel/` folder and `sentinel.jsonc` are
//! still read, with one notice, where the new names are missing. Temp dirs only.

use std::fs;

use hae_config::{LoadOptions, load};

fn write(path: &std::path::Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn agent(description: &str) -> String {
    format!("---\ndescription: {description}\n---\nprompt\n")
}

#[test]
fn old_project_names_are_read_with_a_notice() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(repo.join(".git")).unwrap();
    fs::create_dir_all(tmp.path().join("global")).unwrap();
    write(
        &repo.join("sentinel.jsonc"),
        r#"{"agent": {"a": {"description": "old file"}}}"#,
    );
    write(&repo.join(".sentinel/agents/b.md"), &agent("old folder"));
    let options = LoadOptions {
        cwd: repo.clone(),
        global_dir: Some(tmp.path().join("global")),
        ..LoadOptions::default()
    };
    let loaded = load(&options).unwrap();
    let description = |name: &str| loaded.config.agent[name].description.clone().unwrap();
    assert_eq!(description("a"), "old file");
    assert_eq!(description("b"), "old folder");
    let notices: Vec<_> = loaded
        .warnings
        .iter()
        .filter(|w| w.contains("old name"))
        .collect();
    assert_eq!(notices.len(), 1, "{:#?}", loaded.warnings);
    assert!(notices[0].contains(".sentinel/") && notices[0].contains("sentinel.json(c)"));

    // The new names win and the old files are no longer read; the old folder fills only gaps.
    write(
        &repo.join("hae.jsonc"),
        r#"{"agent": {"c": {"description": "new file"}}}"#,
    );
    write(&repo.join(".hae/agents/b.md"), &agent("new folder"));
    let loaded = load(&options).unwrap();
    assert!(!loaded.config.agent.contains_key("a"));
    assert_eq!(
        loaded.config.agent["b"].description.as_deref(),
        Some("new folder")
    );
    assert_eq!(
        loaded.config.agent["c"].description.as_deref(),
        Some("new file")
    );
    // Nothing is renamed inside the repository.
    assert!(repo.join("sentinel.jsonc").is_file() && repo.join(".sentinel/agents/b.md").is_file());
}
