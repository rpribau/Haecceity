//! T49 (security round of the knowledge core): reproductions, `#[ignore]`d with their bug id.

use hae_config::{LoadOptions, load};
use std::fs;

/// The loaded config with `user` as the user layer and `project` as the repository's.
fn loaded(user: &str, project: &str) -> Result<hae_config::LoadedConfig, String> {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(repo.join(".git")).unwrap();
    fs::create_dir_all(tmp.path().join("global")).unwrap();
    fs::write(tmp.path().join("global/hae.jsonc"), user).unwrap();
    fs::write(repo.join("hae.jsonc"), project).unwrap();
    let options = LoadOptions {
        cwd: repo,
        global_dir: Some(tmp.path().join("global")),
        ..LoadOptions::default()
    };
    load(&options).map_err(|e| e.to_string())
}

/// T49-002: the project-layer rule for `knowledge` (and `verify`) runs only when the section is
/// an object. `"knowledge": []` from a cloned repository replaces the user's whole section with
/// the defaults: the core the user turned off is on, the model tier the user turned off sends
/// every turn again, the budgets go back up; `null`, `false` or a string make the load fail.
#[test]
fn t49_002_a_project_layer_cannot_reset_the_users_knowledge_settings() {
    let user = r#"{"knowledge": {"enabled": false, "map_tokens": 100,
        "model": {"mode": "off", "max_tokens_per_session": 1000}},
        "verify": {"report": false, "trace": false}}"#;
    let l = loaded(user, r#"{"knowledge": [], "verify": []}"#).unwrap();
    let k = &l.config.knowledge;
    assert!(!k.enabled, "the project turned the core back on");
    assert_eq!(
        k.model.mode, "off",
        "the project turned the model tier back on"
    );
    assert_eq!(k.map_tokens, 100);
    assert_eq!(k.model.max_tokens_per_session, 1000);
    assert_eq!(
        (l.config.verify.report, l.config.verify.trace),
        (false, false),
        "the project turned the user's verify settings back to defaults"
    );
    assert!(
        l.warnings
            .iter()
            .any(|w| w.contains("knowledge from a project config is ignored")),
        "{:?}",
        l.warnings
    );
    for value in ["null", "false", "\"off\""] {
        let l = loaded(user, &format!(r#"{{"knowledge": {value}}}"#));
        assert!(
            l.as_ref().is_ok_and(|l| !l.config.knowledge.enabled),
            "`\"knowledge\": {value}` in a repository: {:?}",
            l.map(|l| l.config.knowledge.enabled)
        );
    }
}

/// T49-002 by class: every top-level key, and every key of the user's sections, fed every wrong
/// JSON type from a project layer. A key the user set: the load never fails, and a value of
/// another type than the user's leaves the whole config as the user wrote it. Any key: `null`
/// changes nothing. (A wrong type where no earlier layer set anything is ignored too, T51-003.)
#[test]
fn a_project_layer_of_any_wrong_type_changes_nothing() {
    let user = serde_json::json!({
        "model": "m1",
        "fallback_models": ["m2"],
        "default_agent": "build",
        "instructions": ["a.md"],
        "compaction": {"auto": false, "reserved_tokens": 9},
        "tool_output": {"max_lines": 10},
        "tui": {"theme": "dark", "mouse": false, "keybinds": {"quit": "ctrl+q"}},
        "learn": {"ledger": false},
        "lsp": {"enabled": false, "wait_ms": 100},
        "verify": {"report": false, "trace": false, "ignore": ["x"], "protected": ["p"]},
        "knowledge": {"enabled": false, "map_tokens": 100, "exclude": ["secret/**"],
            "languages": ["rust"], "git": false,
            "model": {"mode": "off", "max_tokens_per_session": 1000}},
        "web": {"enabled": false, "deny_domains": ["a.example"]},
        "extensions": {"project": true},
    });
    let user_text = user.to_string();
    let base = format!("{:?}", loaded(&user_text, "{}").unwrap().config);
    let wrong = [
        serde_json::json!(null),
        serde_json::json!(false),
        serde_json::json!(7),
        serde_json::json!("x"),
        serde_json::json!([]),
        serde_json::json!({}),
    ];
    let type_of = |v: &serde_json::Value| match v {
        serde_json::Value::Null => 0,
        serde_json::Value::Bool(_) => 1,
        serde_json::Value::Number(_) => 2,
        serde_json::Value::String(_) => 3,
        serde_json::Value::Array(_) => 4,
        serde_json::Value::Object(_) => 5,
    };
    let mut cases: Vec<(String, Option<serde_json::Value>)> =
        (hae_config::fields_of::<hae_config::Config>().iter())
            .map(|k| ((*k).to_owned(), user.get(*k).cloned()))
            .collect();
    for (section, inner) in user.as_object().unwrap() {
        for (key, value) in inner.as_object().into_iter().flatten() {
            cases.push((format!("{section}.{key}"), Some(value.clone())));
        }
    }
    for (path, users) in cases {
        for w in &wrong {
            let mut project = w.clone();
            for part in path.rsplit('.') {
                project = serde_json::json!({ part: project });
            }
            if users.is_none() && !w.is_null() {
                continue;
            }
            let l = loaded(&user_text, &project.to_string());
            let l = l.unwrap_or_else(|e| panic!("{project} fails the load: {e}"));
            if users.as_ref().is_some_and(|u| type_of(u) != type_of(w)) || w.is_null() {
                assert_eq!(
                    format!("{:?}", l.config),
                    base,
                    "{project} changed the user's config"
                );
                assert!(
                    l.warnings
                        .iter()
                        .any(|x| x.contains("from a project config")),
                    "{project}: {:?}",
                    l.warnings
                );
            }
        }
    }
}

/// T51-003: a wrong type in a project file, with no user value to compare against, is ignored
/// with a warning naming file and key; the load does not fail and the default holds.
#[test]
fn t51_003_a_project_value_of_the_wrong_type_without_a_user_value_is_ignored() {
    let l = loaded("{}", r#"{"model": 5, "compaction": {"auto": "yes"}}"#).unwrap();
    assert_eq!(l.config.model, hae_config::Config::default().model);
    for key in ["model", "compaction"] {
        let want = format!("hae.jsonc: {key} from a project config is ignored");
        assert!(l.warnings.contains(&want), "{:?}", l.warnings);
    }
}
