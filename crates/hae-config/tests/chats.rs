//! CHATS-IN-ONTOLOGY.md §10.3 (CH1) and audit finding 11 (a blocker): the chat keys' defaults
//! (chats on the map when working alone, nothing a team shares), and the layers that may set
//! them. `team.chats.share` counts only from the person's own config file: not from a project
//! layer, a nested project layer, a project or global plugin, `HAE_CONFIG`,
//! `HAE_CONFIG_CONTENT` or the CLI, and from no layer under a session. Temp dirs only; the
//! environment is the test's map, never the process's.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use hae_config::{ChatsConfig, LoadOptions, LoadedConfig, TeamChatsConfig, load};
use serde_json::json;

const SHARE: &str = r#"{"team": {"chats": {"share": "excerpts"}}}"#;

/// A repo at `<tmp>/repo` (with `.git` and a `sub/` folder) and the person's config folder at
/// `<tmp>/global`.
struct Fixture {
    tmp: tempfile::TempDir,
    options: LoadOptions,
}

impl Fixture {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        fs::create_dir_all(repo.join(".git")).unwrap();
        fs::create_dir_all(repo.join("sub")).unwrap();
        fs::create_dir_all(tmp.path().join("global")).unwrap();
        let options = LoadOptions {
            cwd: repo,
            global_dir: Some(tmp.path().join("global")),
            env: BTreeMap::new(),
            cli_overrides: None,
        };
        Self { tmp, options }
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.tmp.path().join(rel)
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.path(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
    }

    fn load(&self) -> LoadedConfig {
        load(&self.options).unwrap()
    }
}

fn warned(loaded: &LoadedConfig, needle: &str) -> bool {
    loaded.warnings.iter().any(|w| w.contains(needle))
}

#[test]
fn the_defaults_are_the_owners() {
    let k = ChatsConfig::default();
    assert!(k.enabled, "chats are on the map when working alone");
    assert_eq!(
        (k.turn_chars, k.long_chats, k.retrieve, k.retain_days),
        (1_200, 200, true, 0)
    );
    assert_eq!(
        TeamChatsConfig::default().share,
        "off",
        "a team shares nothing of a chat"
    );
    assert_eq!(hae_config::KnowledgeConfig::default().chats, k);
    assert_eq!(hae_config::TeamConfig::default().chats.share, "off");
    // With no config at all.
    let loaded = Fixture::new().load();
    assert!(loaded.config.knowledge.chats.enabled);
    assert_eq!(loaded.config.team.chats.level(), "off");
    // A value that is none of the three is off.
    for (value, level) in [
        ("off", "off"),
        ("notes", "notes"),
        ("excerpts", "excerpts"),
        ("all", "off"),
        ("", "off"),
    ] {
        let t = TeamChatsConfig {
            share: value.into(),
        };
        assert_eq!(t.level(), level, "{value}");
    }
    assert_eq!(
        ChatsConfig {
            turn_chars: 10,
            ..k.clone()
        }
        .turn_chars(),
        300
    );
    assert_eq!(
        ChatsConfig {
            turn_chars: 9_000,
            ..k
        }
        .turn_chars(),
        4_000
    );
}

#[test]
fn the_persons_own_file_sets_every_chat_key() {
    let fx = Fixture::new();
    fx.write(
        "global/hae.jsonc",
        r#"{"knowledge": {"chats": {"enabled": false, "turn_chars": 600, "long_chats": 10,
             "retrieve": false, "retain_days": 30}},
            "team": {"chats": {"share": "notes"}}}"#,
    );
    let loaded = fx.load();
    assert_eq!(
        loaded.config.knowledge.chats,
        ChatsConfig {
            enabled: false,
            turn_chars: 600,
            long_chats: 10,
            retrieve: false,
            retain_days: 30
        }
    );
    assert_eq!(loaded.config.team.chats.share, "notes");
    assert!(!warned(&loaded, "team.chats"), "{:?}", loaded.warnings);
    assert!(
        !warned(&loaded, "unknown config key"),
        "{:?}",
        loaded.warnings
    );
}

/// Every project layer: the root's `hae.jsonc`, a nested folder's (the cwd below the root) and
/// a project plugin's config. None turns sharing on or sets any chat key.
#[test]
fn a_project_cannot_set_a_chat_key() {
    let fx = Fixture::new();
    fx.write(
        "global/hae.jsonc",
        r#"{"knowledge": {"chats": {"enabled": false}}}"#,
    );
    let attempt = r#"{"team": {"chats": {"share": "excerpts"}},
        "knowledge": {"chats": {"enabled": true, "turn_chars": 4000, "long_chats": 500,
                                "retrieve": true, "retain_days": 1}}}"#;
    fx.write("repo/hae.jsonc", attempt);
    fx.write("repo/sub/hae.jsonc", attempt);
    fx.write(
        "repo/.hae/plugins/p/plugin.jsonc",
        &json!({"name": "p", "hae_plugin": 1, "config": serde_json::from_str::<serde_json::Value>(attempt).unwrap()})
            .to_string(),
    );
    for cwd in ["repo", "repo/sub"] {
        let mut options = fx.options.clone();
        options.cwd = fx.path(cwd);
        let loaded = load(&options).unwrap();
        assert_eq!(loaded.config.team.chats.level(), "off", "{cwd}");
        assert_eq!(
            loaded.config.knowledge.chats,
            ChatsConfig {
                enabled: false,
                ..ChatsConfig::default()
            },
            "{cwd}"
        );
        assert!(
            warned(&loaded, "team.chats from a project config is ignored"),
            "{cwd}: {:?}",
            loaded.warnings
        );
        assert!(
            warned(&loaded, "knowledge.chats from a project config is ignored"),
            "{cwd}: {:?}",
            loaded.warnings
        );
        assert!(
            warned(
                &loaded,
                "plugin 'p': config key `team` is not accepted from a plugin"
            ),
            "{cwd}: {:?}",
            loaded.warnings
        );
    }
}

/// `[A11]`: a variable, the CLI or a global plugin is something a script, a hook or a model's
/// `bash` can hand a child `hae`. Each sets the other chat keys (they are the person's), never
/// `team.chats.share`.
#[test]
fn no_variable_cli_or_plugin_turns_sharing_on() {
    let other =
        r#"{"team": {"chats": {"share": "excerpts"}}, "knowledge": {"chats": {"long_chats": 7}}}"#;
    // HAE_CONFIG (a file outside the project).
    let fx = Fixture::new();
    fx.write("elsewhere/x.jsonc", other);
    let mut options = fx.options.clone();
    options.env.insert(
        "HAE_CONFIG".into(),
        fx.path("elsewhere/x.jsonc").display().to_string(),
    );
    let loaded = load(&options).unwrap();
    assert_eq!(loaded.config.team.chats.level(), "off", "HAE_CONFIG");
    assert_eq!(
        loaded.config.knowledge.chats.long_chats, 7,
        "HAE_CONFIG sets the person's keys"
    );
    assert!(
        warned(
            &loaded,
            "team.chats.share counts only in your own config file"
        ),
        "{:?}",
        loaded.warnings
    );
    // HAE_CONFIG_CONTENT.
    let fx = Fixture::new();
    let mut options = fx.options.clone();
    options
        .env
        .insert("HAE_CONFIG_CONTENT".into(), other.into());
    let loaded = load(&options).unwrap();
    assert_eq!(
        loaded.config.team.chats.level(),
        "off",
        "HAE_CONFIG_CONTENT"
    );
    assert_eq!(loaded.config.knowledge.chats.long_chats, 7);
    assert!(warned(
        &loaded,
        "team.chats.share counts only in your own config file"
    ));
    // The CLI's overrides (`--config`).
    let fx = Fixture::new();
    let mut options = fx.options.clone();
    options.cli_overrides = Some(serde_json::from_str(other).unwrap());
    let loaded = load(&options).unwrap();
    assert_eq!(loaded.config.team.chats.level(), "off", "CLI");
    assert_eq!(loaded.config.knowledge.chats.long_chats, 7);
    assert!(warned(
        &loaded,
        "team.chats.share counts only in your own config file"
    ));
    // A plugin in the person's own folder.
    let fx = Fixture::new();
    fx.write(
        "global/plugins/g/plugin.jsonc",
        &json!({"name": "g", "hae_plugin": 1, "config": serde_json::from_str::<serde_json::Value>(SHARE).unwrap()}).to_string(),
    );
    let loaded = fx.load();
    assert_eq!(loaded.config.team.chats.level(), "off", "global plugin");
    // None of them changes the person's own level either: "notes" stays "notes".
    let fx = Fixture::new();
    fx.write(
        "global/hae.jsonc",
        r#"{"team": {"chats": {"share": "notes"}}}"#,
    );
    let mut options = fx.options.clone();
    options
        .env
        .insert("HAE_CONFIG_CONTENT".into(), SHARE.into());
    options.cli_overrides = Some(serde_json::from_str(SHARE).unwrap());
    assert_eq!(load(&options).unwrap().config.team.chats.share, "notes");
}

/// Under a session (`HAE_UNDER_SESSION`, set on every child of the engine) not even the person's
/// file counts: a child `hae` cannot share, whatever its config folder.
#[test]
fn under_a_session_no_layer_counts() {
    let fx = Fixture::new();
    fx.write("global/hae.jsonc", SHARE);
    assert_eq!(fx.load().config.team.chats.share, "excerpts", "the control");
    let mut options = fx.options.clone();
    options
        .env
        .insert(hae_config::UNDER_SESSION.into(), "1".into());
    let loaded = load(&options).unwrap();
    assert_eq!(loaded.config.team.chats.level(), "off");
    assert!(
        warned(&loaded, "team.chats.share is ignored under a session"),
        "{:?}",
        loaded.warnings
    );
}

/// T116-001: a list is read as the struct's fields in order, so it is no way round the rule: not at
/// `team.chats`, not at `team`, from no source that may not share, and not under a session.
#[test]
fn a_list_does_not_turn_sharing_on() {
    let whole = json!({"team": [null, "ask", "work", [], [], 15, 30, 600, false, 3, 90, 200, 50,
                                false, {"share": "excerpts"}]});
    let chats = json!({"team": {"chats": ["excerpts"], "stalled_days": 9}});
    for attempt in [&chats, &whole] {
        for source in ["HAE_CONFIG", "HAE_CONFIG_CONTENT", "cli", "session"] {
            let fx = Fixture::new();
            let mut options = fx.options.clone();
            match source {
                "HAE_CONFIG" => {
                    fx.write("elsewhere/x.jsonc", &attempt.to_string());
                    let file = fx.path("elsewhere/x.jsonc").display().to_string();
                    options.env.insert(source.into(), file);
                }
                "HAE_CONFIG_CONTENT" => {
                    options.env.insert(source.into(), attempt.to_string());
                }
                "cli" => options.cli_overrides = Some(attempt.clone()),
                _ => {
                    fx.write("global/hae.jsonc", &attempt.to_string());
                    let mark = hae_config::UNDER_SESSION.into();
                    options.env.insert(mark, "1".into());
                }
            }
            let loaded = load(&options).unwrap();
            assert_eq!(
                loaded.config.team.chats.level(),
                "off",
                "{source} {attempt}"
            );
            assert!(warned(&loaded, "team.chats.share"), "{source} {attempt}");
            // What the person may set there still counts.
            if attempt == &chats {
                assert_eq!(loaded.config.team.stalled_days, 9, "{source}");
            }
        }
    }
}
