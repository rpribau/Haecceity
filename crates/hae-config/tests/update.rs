//! UPDATE.md S7, §7.2: who may set `update.check`. Temp dirs only; the environment is the test's map.

use std::fs;

use hae_config::{LoadOptions, LoadedConfig, load};
use serde_json::{Value, json};

/// The config where the person's file is `own` and `value` comes from `source`: a file below the folder, or a name.
fn loaded(own: Value, source: &str, value: &Value) -> LoadedConfig {
    let tmp = tempfile::tempdir().unwrap();
    let write = |rel: &str, value: &Value| {
        let path = tmp.path().join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, value.to_string()).unwrap();
        path.display().to_string()
    };
    fs::create_dir_all(tmp.path().join("repo/.git")).unwrap();
    fs::create_dir_all(tmp.path().join("repo/sub")).unwrap();
    write("global/hae.jsonc", &own);
    let mut options = LoadOptions {
        cwd: tmp.path().join("repo/sub"),
        global_dir: Some(tmp.path().join("global")),
        ..Default::default()
    };
    match source {
        "HAE_CONFIG" => {
            let path = write("elsewhere/x.jsonc", value);
            options.env.insert(source.into(), path);
        }
        "HAE_CONFIG_CONTENT" => {
            options.env.insert(source.into(), value.to_string());
        }
        "CLI" => options.cli_overrides = Some(value.clone()),
        file => {
            write(file, value);
        }
    }
    load(&options).unwrap()
}

fn check(on: bool) -> Value {
    json!({"update": {"check": on}})
}

#[test]
fn a_project_a_plugin_and_the_environment_cannot_switch_the_check_on() {
    // On by default, and off is said by the person alone.
    assert!(
        loaded(json!({}), "HAE_CONFIG_CONTENT", &json!({}))
            .config
            .update
            .check
    );
    // Question 7: a repository can neither switch it on nor hide a release.
    for own in [true, false] {
        for source in ["repo/hae.jsonc", "repo/sub/hae.jsonc"] {
            let l = loaded(check(own), source, &check(!own));
            assert_eq!(l.config.update.check, own, "{source}");
            let said = "update.check from a project config is ignored";
            assert!(
                l.warnings.iter().any(|w| w.contains(said)),
                "{:?}",
                l.warnings
            );
        }
        for source in [
            "repo/.hae/plugins/p/plugin.jsonc",
            "global/plugins/p/plugin.jsonc",
        ] {
            let plugin = json!({"name": "p", "hae_plugin": 1, "config": check(!own)});
            let l = loaded(check(own), source, &plugin);
            assert_eq!(l.config.update.check, own, "{source}");
            let said = "config key `update` is not accepted from a plugin";
            assert!(
                l.warnings.iter().any(|w| w.contains(said)),
                "{:?}",
                l.warnings
            );
        }
    }
    for source in ["HAE_CONFIG", "HAE_CONFIG_CONTENT", "CLI"] {
        // Every form serde reads as "on", a list and a missing field included.
        for on in [
            check(true),
            json!({"update": {}}),
            json!({"update": []}),
            json!({"update": [true]}),
        ] {
            let l = loaded(check(false), source, &on);
            assert!(!l.config.update.check, "{source} {on}");
            let said = "update.check can only be switched off here";
            assert!(
                l.warnings.iter().any(|w| w.contains(said)),
                "{:?}",
                l.warnings
            );
        }
        let l = loaded(check(true), source, &check(false));
        assert!(!l.config.update.check, "{source}");
    }
}
