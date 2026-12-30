//! TERMINAL-PANE.md D14, §10.4 (TM1): who may set `terminal.enabled`. A shell of the person's
//! account opens from the page only as the person's own config file says: a project's files, a
//! nested folder's and a plugin never set it; `HAE_CONFIG`, `HAE_CONFIG_CONTENT` and the CLI can
//! only switch it off. Temp dirs only; the environment is the test's map, never the process's.

use std::fs;
use std::path::Path;

use hae_config::{LoadOptions, LoadedConfig, load};
use serde_json::{Value, json};

/// `<tmp>/global` with `own` as the person's file, and a repo `<tmp>/repo` with a `sub/` folder.
fn fixture(own: &Value) -> (tempfile::TempDir, LoadOptions) {
    let tmp = tempfile::tempdir().unwrap();
    fs::create_dir_all(tmp.path().join("repo/.git")).unwrap();
    fs::create_dir_all(tmp.path().join("repo/sub")).unwrap();
    write(tmp.path(), "global/hae.jsonc", own);
    let options = LoadOptions {
        cwd: tmp.path().join("repo/sub"),
        global_dir: Some(tmp.path().join("global")),
        ..Default::default()
    };
    (tmp, options)
}

fn write(tmp: &Path, rel: &str, value: &Value) {
    let path = tmp.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, value.to_string()).unwrap();
}

fn warned(loaded: &LoadedConfig, needle: &str) -> bool {
    loaded.warnings.iter().any(|w| w.contains(needle))
}

fn terminal(enabled: bool) -> Value {
    json!({"terminal": {"enabled": enabled}})
}

#[test]
fn terminals_are_on_by_default_and_the_persons_file_decides() {
    for (own, enabled) in [
        (json!({}), true),
        (terminal(false), false),
        (terminal(true), true),
    ] {
        let (_tmp, options) = fixture(&own);
        let loaded = load(&options).unwrap();
        assert_eq!(loaded.config.terminal.enabled, enabled, "{own}");
        assert!(!warned(&loaded, "terminal"), "{:?}", loaded.warnings);
    }
}

#[test]
fn terminal_enabled_is_never_set_by_a_project_a_nested_layer_or_a_plugin() {
    let plugin = |enabled| json!({"name": "p", "hae_plugin": 1, "config": terminal(enabled)});
    for own in [true, false] {
        for (rel, value, warning) in [
            (
                "repo/hae.jsonc",
                terminal(!own),
                "terminal.enabled from a project config is ignored",
            ),
            (
                "repo/sub/hae.jsonc",
                terminal(!own),
                "terminal.enabled from a project config is ignored",
            ),
            (
                "repo/hae.jsonc",
                json!({"terminal": [!own]}),
                "terminal from a project config is ignored",
            ),
            (
                "repo/.hae/plugins/p/plugin.jsonc",
                plugin(!own),
                "config key `terminal` is not accepted from a plugin",
            ),
            (
                "global/plugins/p/plugin.jsonc",
                plugin(!own),
                "config key `terminal` is not accepted from a plugin",
            ),
        ] {
            let (tmp, options) = fixture(&terminal(own));
            write(tmp.path(), rel, &value);
            let loaded = load(&options).unwrap();
            assert_eq!(loaded.config.terminal.enabled, own, "{rel} {value}");
            assert!(warned(&loaded, warning), "{rel}: {:?}", loaded.warnings);
        }
    }
}

#[test]
fn the_environment_and_the_cli_can_only_switch_terminals_off() {
    // Every form serde reads as "on", a list and a missing field included.
    let on = [
        terminal(true),
        json!({"terminal": {}}),
        json!({"terminal": []}),
        json!({"terminal": [true]}),
    ];
    let cases = (on.iter().map(|v| (v.clone(), false))).chain([(terminal(false), true)]);
    for (value, switches_off) in cases {
        for source in ["HAE_CONFIG", "HAE_CONFIG_CONTENT", "CLI"] {
            // The person's file says the opposite of what the source asks for.
            let (tmp, mut options) = fixture(&terminal(switches_off));
            match source {
                "HAE_CONFIG" => {
                    write(tmp.path(), "elsewhere/x.jsonc", &value);
                    let path = tmp.path().join("elsewhere/x.jsonc");
                    (options.env).insert(source.into(), path.display().to_string());
                }
                "HAE_CONFIG_CONTENT" => {
                    options.env.insert(source.into(), value.to_string());
                }
                _ => options.cli_overrides = Some(value.clone()),
            }
            let loaded = load(&options).unwrap();
            assert!(!loaded.config.terminal.enabled, "{source} {value}");
            assert_eq!(
                warned(&loaded, "terminal.enabled can only be switched off here"),
                !switches_off,
                "{source} {value}: {:?}",
                loaded.warnings
            );
        }
    }
}
