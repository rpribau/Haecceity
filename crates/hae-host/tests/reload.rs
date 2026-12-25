//! ST3a (docs/design/SETTINGS-UI.md §7.4, audit `[A13]`): a settings file that breaks after the
//! start is reported, not silent. Temp folders only; no provider is contacted.

mod common;

use common::Scripted;
use hae_host::Host;

#[test]
fn a_broken_file_after_the_start_is_reported_not_silent() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    let global = dir.path().join("global");
    std::fs::create_dir_all(project.join(".git")).unwrap();
    std::fs::create_dir_all(&global).unwrap();
    let file = global.join("hae.jsonc");
    std::fs::write(
        &file,
        r#"{"model": "nvidia/a", "learn": {"ledger": false}}"#,
    )
    .unwrap();
    let options = hae_config::LoadOptions {
        cwd: project.clone(),
        global_dir: Some(global.clone()),
        ..Default::default()
    };
    let loaded = hae_config::load(&options).unwrap();
    let host = Host::from_parts(
        loaded,
        Scripted::new(Vec::new()),
        project,
        Vec::new(),
        dir.path().join("data"),
        Some(dir.path().join("state")),
    )
    .unwrap()
    .with_reload(options);
    assert_eq!(host.current().config.model.as_deref(), Some("nvidia/a"));
    assert_eq!(host.config_problem(), None);

    // A hand edit closes the object with a bracket; the value before it is secret-looking.
    std::fs::write(
        &file,
        "{\"model\": \"nvidia/b\",\n \"api\": \"sk-planted\" ]",
    )
    .unwrap();
    let now = host.current();
    assert_eq!(
        now.config.model.as_deref(),
        Some("nvidia/a"),
        "the start's config"
    );
    let problem = host.config_problem().expect("the problem is kept");
    assert!(problem.contains("hae.jsonc"), "{problem}");
    assert!(problem.contains("line 2"), "{problem}");
    assert!(!problem.contains("sk-planted"), "{problem}");
    let said = &now.warnings[0];
    assert!(
        said.starts_with("Your settings file cannot be read (")
            && said
                .ends_with("New chats use the settings Haecceity started with until it is fixed."),
        "the new chat is told: {said}"
    );

    // A value of the wrong type is named by its key, never quoted.
    std::fs::write(&file, r#"{"lsp": {"wait_ms": "sk-planted"}}"#).unwrap();
    let _ = host.current();
    let problem = host.config_problem().unwrap();
    assert!(!problem.contains("sk-planted"), "{problem}");
    assert!(problem.starts_with("lsp"), "{problem}");

    // Fixed: the report goes away and the new value applies.
    std::fs::write(&file, r#"{"model": "nvidia/c"}"#).unwrap();
    assert_eq!(host.current().config.model.as_deref(), Some("nvidia/c"));
    assert_eq!(host.config_problem(), None);
}
