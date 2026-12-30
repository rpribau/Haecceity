//! SIDEBAR.md §6.3, §7.4 (SB6): who may set `folders.browse`. A paired page walks the folders of this
//! computer only as the person's own config file says: no project, nested folder or plugin sets it; the
//! environment and the CLI can only switch it off. Temp dirs only.

use std::path::Path;

use hae_config::{LoadOptions, load};
use serde_json::{Value, json};

fn folders(browse: bool) -> Value {
    json!({"folders": {"browse": browse}})
}

fn write(tmp: &Path, rel: &str, value: &Value) {
    let path = tmp.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, value.to_string()).unwrap();
}

/// `folders.browse` with `own` as the person's file and `value` from `source`, and whether it was said.
fn loaded(own: &Value, source: &str, value: &Value) -> (bool, String) {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("repo/.git")).unwrap();
    std::fs::create_dir_all(tmp.path().join("repo/sub")).unwrap();
    write(tmp.path(), "global/hae.jsonc", own);
    let mut options = LoadOptions {
        cwd: tmp.path().join("repo/sub"),
        global_dir: Some(tmp.path().join("global")),
        ..Default::default()
    };
    match source {
        "" => {}
        "HAE_CONFIG" => {
            write(tmp.path(), "x.jsonc", value);
            let path = tmp.path().join("x.jsonc").display().to_string();
            options.env.insert(source.into(), path);
        }
        "HAE_CONFIG_CONTENT" => {
            options.env.insert(source.into(), value.to_string());
        }
        "CLI" => options.cli_overrides = Some(value.clone()),
        file => write(tmp.path(), file, value),
    }
    let loaded = load(&options).unwrap();
    (loaded.config.folders.browse, loaded.warnings.join("\n"))
}

#[test]
fn the_persons_file_alone_turns_the_folder_chooser_on() {
    let none = json!({});
    assert!(loaded(&none, "", &none).0, "on by default");
    for own in [true, false] {
        assert_eq!(loaded(&folders(own), "", &none), (own, String::new()));
        let plugin = json!({"name": "p", "hae_plugin": 1, "config": folders(!own)});
        for (source, value, said) in [
            (
                "repo/hae.jsonc",
                folders(!own),
                "folders.browse from a project config is ignored",
            ),
            (
                "repo/sub/hae.jsonc",
                folders(!own),
                "folders.browse from a project config is ignored",
            ),
            (
                "repo/hae.jsonc",
                json!({"folders": [!own]}),
                "folders from a project config is ignored",
            ),
            (
                "global/plugins/p/plugin.jsonc",
                plugin,
                "config key `folders` is not accepted from a plugin",
            ),
        ] {
            let (browse, warnings) = loaded(&folders(own), source, &value);
            assert_eq!(browse, own, "{source} {value}");
            assert!(warnings.contains(said), "{source}: {warnings}");
        }
    }
    for source in ["HAE_CONFIG", "HAE_CONFIG_CONTENT", "CLI"] {
        assert!(
            !loaded(&folders(true), source, &folders(false)).0,
            "{source}"
        );
        // Every form serde reads as "on".
        for on in [
            folders(true),
            json!({"folders": {}}),
            json!({"folders": []}),
        ] {
            let (browse, warnings) = loaded(&folders(false), source, &on);
            assert!(!browse, "{source} {on}");
            assert!(
                warnings.contains("folders.browse can only be switched off here"),
                "{source}: {warnings}"
            );
        }
    }
}
