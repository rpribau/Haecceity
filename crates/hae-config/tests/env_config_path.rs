//! T58-007: a `HAE_CONFIG` that is relative, or that resolves inside the project, is not read as a
//! layer, so the project's own `hae.jsonc` cannot set `forge.*` through it. Temp dirs only.

use std::fs;

use hae_config::{LoadOptions, load};

const FORGE: &str = r#"{"forge": {"git.home.arpa": {"kind": "gitea", "allow_private": true}}}"#;

fn options(repo: &std::path::Path, global: &std::path::Path, hae_config: &str) -> LoadOptions {
    let mut options = LoadOptions {
        cwd: repo.to_path_buf(),
        global_dir: Some(global.to_path_buf()),
        ..LoadOptions::default()
    };
    options
        .env
        .insert("HAE_CONFIG".into(), hae_config.to_owned());
    options
}

#[test]
fn a_relative_or_in_project_hae_config_is_refused_with_one_warning() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(repo.join(".git")).unwrap();
    fs::create_dir_all(tmp.path().join("global")).unwrap();
    fs::write(repo.join("hae.jsonc"), FORGE).unwrap();
    let global = tmp.path().join("global");

    // The project's own file, named relatively: it would be read as a non-project layer.
    let loaded = load(&options(&repo, &global, "hae.jsonc")).unwrap();
    assert!(loaded.config.forge.is_empty());
    let refused: Vec<_> = loaded
        .warnings
        .iter()
        .filter(|w| w.starts_with("HAE_CONFIG"))
        .collect();
    assert_eq!(refused.len(), 1, "{:#?}", loaded.warnings);
    assert!(refused[0].contains("must be an absolute path"));

    // The same file by its absolute path, inside the project: refused too.
    let inside = repo.join("hae.jsonc");
    let loaded = load(&options(&repo, &global, &inside.display().to_string())).unwrap();
    assert!(loaded.config.forge.is_empty());
    assert!(
        loaded
            .warnings
            .iter()
            .any(|w| w.starts_with("HAE_CONFIG") && w.contains("inside the project")),
        "{:#?}",
        loaded.warnings
    );

    // An absolute file outside the project is the person's own, and is read.
    let mine = tmp.path().join("mine.jsonc");
    fs::write(&mine, FORGE).unwrap();
    let loaded = load(&options(&repo, &global, &mine.display().to_string())).unwrap();
    assert!(loaded.config.forge["git.home.arpa"].allow_private);
}
