//! T45 (WE13), held: a project layer's `web` object can only restrict (S17), tried with value shapes the WE9
//! unit test does not use.

use hae_config::web::restrict_project;
use serde_json::{Value, json};

fn run(project: Value, merged: Value) -> Value {
    let mut object = json!({ "web": project }).as_object().unwrap().clone();
    let mut warnings = Vec::new();
    restrict_project(&mut object, &merged, "p.json", &mut warnings);
    object.get("web").cloned().unwrap_or(Value::Null)
}

#[test]
fn s17_odd_shapes_from_a_project_never_loosen() {
    let user = json!({"web": {"deny_domains": ["a.example"], "limits": {"searches_per_turn": 3}}});
    // Wrong types, negative and fractional numbers, a string "false", nested surprises: all dropped.
    let web = run(
        json!({
            "enabled": "false",
            "deny_domains": "b.example",
            "limits": {"searches_per_turn": 3.5, "searches_per_session": -1, "fetches_per_turn": "1"},
            "fetch": {"timeout_s": 1e9},
            "sources": {"github": {"enabled": false, "key_env": "HOME"}, "hn": true},
            "index": {"record": "false"},
            "server": null,
            "allow_domains": [],
        }),
        user.clone(),
    );
    assert_eq!(
        web,
        json!({"sources": {"github": {"enabled": false}}, "limits": {}, "fetch": {}, "index": {}}),
        "{web}"
    );
    // An empty deny list keeps the user's entries; a raise of a limit the user lowered is dropped.
    let web = run(
        json!({"deny_domains": [], "limits": {"searches_per_turn": 4}}),
        user,
    );
    assert_eq!(
        web,
        json!({"deny_domains": ["a.example"], "limits": {}}),
        "{web}"
    );
    // `web` that is not an object is removed whole.
    assert_eq!(run(json!(["x"]), json!({})), Value::Null);
}
