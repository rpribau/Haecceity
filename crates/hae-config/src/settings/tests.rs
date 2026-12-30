use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::*;
use crate::web::{
    WebCacheConfig, WebConfig, WebCrawlConfig, WebFetchConfig, WebIndexConfig, WebLimits,
    WebServerConfig, WebSourceConfig,
};
use crate::*;

/// The maps of `Config` whose entries are named by an id (`*`).
const MAP_KEYS: &[&str] = &[
    "providers",
    "models",
    "agent",
    "command",
    "mcp",
    "hooks",
    "lsp.servers",
    "forge",
    "web.sources",
];

fn fields(section: &str) -> Vec<&'static str> {
    let list: &[&str] = match section {
        "" => fields_of::<Config>(),
        "provider" => fields_of::<ProviderConfig>(),
        "providers.*" => fields_of::<ProviderEntry>(),
        "models.*" => fields_of::<ModelOverride>(),
        "agent.*" => fields_of::<AgentConfig>(),
        "command.*" => fields_of::<CommandConfig>(),
        // A tagged enum: its variants' own fields, then the options every server takes.
        "mcp.*" => {
            let mut all = vec![
                "type",
                "command",
                "cwd",
                "environment",
                "url",
                "headers",
                "enabled",
                "timeout_ms",
            ];
            all.extend(fields_of::<McpServerOptions>());
            return all;
        }
        "mcp.*.oauth" => fields_of::<McpOAuthConfig>(),
        "hooks.*" => fields_of::<HookConfig>(),
        "compaction" => fields_of::<CompactionConfig>(),
        "tool_output" => fields_of::<ToolOutputConfig>(),
        "tui" => fields_of::<TuiConfig>(),
        "ui" => fields_of::<UiConfig>(),
        "learn" => fields_of::<LearnConfig>(),
        "extensions" => fields_of::<ExtensionsConfig>(),
        "skills" => fields_of::<SkillsConfig>(),
        "plugins" => fields_of::<PluginsConfig>(),
        "lsp" => fields_of::<LspConfig>(),
        "lsp.servers.*" => fields_of::<LspServerConfig>(),
        "verify" => fields_of::<VerifyConfig>(),
        "knowledge" => fields_of::<KnowledgeConfig>(),
        "knowledge.model" => fields_of::<KnowledgeModelConfig>(),
        "knowledge.chats" => fields_of::<ChatsConfig>(),
        "team" => fields_of::<TeamConfig>(),
        "team.chats" => fields_of::<TeamChatsConfig>(),
        "forge.*" => fields_of::<ForgeConfig>(),
        "web" => fields_of::<WebConfig>(),
        "web.sources.*" => fields_of::<WebSourceConfig>(),
        "web.limits" => fields_of::<WebLimits>(),
        "web.fetch" => fields_of::<WebFetchConfig>(),
        "web.cache" => fields_of::<WebCacheConfig>(),
        "web.index" => fields_of::<WebIndexConfig>(),
        "web.crawl" => fields_of::<WebCrawlConfig>(),
        "web.server" => fields_of::<WebServerConfig>(),
        "mcp_catalog" => fields_of::<McpCatalogConfig>(),
        "isolation" => fields_of::<IsolationConfig>(),
        "subagents" => fields_of::<SubagentsConfig>(),
        "terminal" => fields_of::<TerminalConfig>(),
        "folders" => fields_of::<FoldersConfig>(),
        "update" => fields_of::<UpdateConfig>(),
        _ => &[],
    };
    list.to_vec()
}

/// Every leaf key of the schema as a pattern, `*` for an entry id.
fn schema_keys() -> Vec<String> {
    let mut keys = Vec::new();
    let mut todo = vec![String::new()];
    while let Some(section) = todo.pop() {
        let names = fields(&section);
        assert!(!names.is_empty(), "no fields for {section:?}");
        for name in names {
            let key = if section.is_empty() {
                name.to_owned()
            } else {
                format!("{section}.{name}")
            };
            if MAP_KEYS.contains(&key.as_str()) {
                todo.push(format!("{key}.*"));
            } else if !fields(&key).is_empty() {
                todo.push(key);
            } else {
                keys.push(key);
            }
        }
    }
    keys
}

/// D1: a key of `Config` with no row, or a row with no key, fails the build. A new key cannot
/// reach the page unclassified.
#[test]
fn every_config_key_has_a_settings_row() {
    let keys = schema_keys();
    assert!(keys.len() > 150, "{}", keys.len());
    let patterns: Vec<&str> = ROWS.iter().map(|r| r.pattern).collect();
    let missing: Vec<&String> = keys
        .iter()
        .filter(|k| !patterns.contains(&k.as_str()))
        .collect();
    assert!(missing.is_empty(), "keys with no settings row: {missing:?}");
    let stale: Vec<&&str> = patterns
        .iter()
        .filter(|p| !keys.iter().any(|k| k == *p))
        .collect();
    assert!(stale.is_empty(), "rows that name no key: {stale:?}");
    let unique: BTreeSet<&str> = patterns.iter().copied().collect();
    assert_eq!(unique.len(), patterns.len(), "a pattern is listed twice");
    for map in MAPS {
        assert!(MAP_KEYS.contains(&map.key), "{}", map.key);
        let fields = map.fields();
        assert!(!fields.is_empty(), "{}", map.key);
        for required in map.required {
            assert!(
                fields.iter().any(|f| f.name == *required),
                "{}.{required}",
                map.key
            );
        }
    }
    assert_eq!(MAPS.len(), MAP_KEYS.len());
}

/// `[A1]`: a host and a model id hold dots and slashes; a path is matched segment by segment.
#[test]
fn a_path_with_a_dotted_id_matches_its_pattern() {
    let row = row_for(&["forge", "git.example.com", "allow_private"]).unwrap();
    assert_eq!(row.pattern, "forge.*.allow_private");
    let row = row_for(&["models", "meta/llama-3.1-70b", "enable_thinking"]).unwrap();
    assert_eq!(row.pattern, "models.*.enable_thinking");
    assert_eq!(
        row_for(&["mcp", "docs", "oauth", "scope"]).unwrap().pattern,
        "mcp.*.oauth.scope"
    );
    // One name under a map of names; nothing deeper, no empty segment, no dotted guess.
    assert_eq!(
        row_for(&["mcp", "docs", "headers", "Authorization"])
            .unwrap()
            .pattern,
        "mcp.*.headers"
    );
    assert!(row_for(&["mcp", "docs", "headers", "A", "b"]).is_none());
    assert!(row_for(&["forge", "", "kind"]).is_none());
    assert!(row_for(&["forge.git.example.com.allow_private"]).is_none());
    assert!(row_for(&["forge", "git", "example", "com", "allow_private"]).is_none());
    assert!(row_for::<&str>(&[]).is_none());
    assert_eq!(map_for(&["forge", "git.example.com"]).unwrap().key, "forge");
    assert_eq!(
        map_for(&["lsp", "servers", "ra"]).unwrap().key,
        "lsp.servers"
    );
    assert!(map_for(&["lsp", "servers"]).is_none());
    assert_eq!(
        shown_key(&["forge", "git.example.com", "allow_private"]),
        r#"forge."git.example.com".allow_private"#
    );
    assert_eq!(shown_key(&["compaction", "auto"]), "compaction.auto");
}

/// D4: the host draws a confirmation from the table's fixed sentences; a `never` row says why.
#[test]
fn every_confirmed_row_has_a_sentence() {
    for row in ROWS {
        match row.class {
            SettingClass::Direct => assert!(row.why.is_empty(), "{}", row.pattern),
            _ => assert!(
                row.why.ends_with('.') && row.why.len() > 20,
                "{} has no sentence",
                row.pattern
            ),
        }
        if row.weakening {
            assert_ne!(row.class, SettingClass::Direct, "{}", row.pattern);
        }
        if row.dir != Dir::None {
            assert_ne!(
                row.class,
                SettingClass::Direct,
                "{}: a direction on a direct row",
                row.pattern
            );
        }
    }
}

fn wrong(kind: &Kind) -> Vec<Value> {
    let mut bad = vec![json!({"nested": {"deep": 1}})];
    if !matches!(kind, Kind::Bool) {
        bad.push(json!(true));
    }
    if !matches!(kind, Kind::Int { .. } | Kind::Float { .. }) {
        bad.push(json!(7));
    }
    match kind {
        Kind::Int { min, max, .. } => {
            bad.extend([json!(min - 1), json!(max + 1), json!("3"), json!(1.5)])
        }
        Kind::Float { min, max } => bad.extend([json!(min - 1.0), json!(max + 1.0)]),
        Kind::Choice(_) => bad.push(json!("no-such-value")),
        Kind::Text(max) => bad.extend([
            json!(""),
            json!("a\nb"),
            json!("x".repeat(*max as usize + 1)),
        ]),
        Kind::Model { .. } => bad.extend([json!("no slash"), json!("a b/c"), json!("")]),
        Kind::Models(max) => bad.extend([json!(["bad id"]), json!(vec!["a/b"; *max as usize + 1])]),
        Kind::Agent => bad.extend([json!("../x"), json!("a b")]),
        Kind::List { item_max, .. } => bad.extend([
            json!([""]),
            json!(["x".repeat(*item_max as usize + 1)]),
            json!([1]),
        ]),
        Kind::Words(_) => bad.extend([json!([]), json!([""]), json!("x")]),
        Kind::Map(_) => bad.extend([json!({"a": [1]}), json!({"": "x"})]),
        _ => {}
    }
    bad
}

fn right(row: &Row) -> Option<Value> {
    Some(match row.kind {
        Kind::Bool => json!(false),
        Kind::Choice(values) => json!(values[0]),
        Kind::Int { min, .. } => json!(min),
        Kind::Float { min, .. } => json!(min),
        Kind::Text(_) => {
            if row.kind == URL {
                json!("https://x.example")
            } else {
                json!("x")
            }
        }
        Kind::LongText(_) => json!("line one\nline two"),
        Kind::Model { .. } => json!("nvidia/m"),
        Kind::Models(_) => json!(["nvidia/m"]),
        Kind::Agent => json!("build"),
        Kind::List { .. } => json!(["rust"]),
        Kind::Map(_) => json!({"a": 1}),
        Kind::Words(_) => json!(["x", "--flag"]),
        Kind::Path => json!("p"),
        Kind::Rules => json!({"bash": {"git *": "ask"}}),
        Kind::SecretMap(_) | Kind::Opaque => return None,
    })
}

/// D7 and `[A2]`: every kind refuses a value of another shape and any value that names a file
/// or a variable, with a fixed sentence; a value of its kind passes.
#[test]
fn a_value_of_the_wrong_kind_is_refused_for_every_kind() {
    let mut kinds = std::collections::HashSet::new();
    for row in ROWS {
        kinds.insert(std::mem::discriminant(&row.kind));
        for bad in wrong(&row.kind) {
            let why = row
                .check(&bad)
                .expect_err(&format!("{} took {bad}", row.pattern));
            assert!(!why.contains("invalid type") && !why.is_empty(), "{why}");
        }
        for reference in [
            json!("{env:HOME}"),
            json!(["{file:~/.ssh/id_rsa}"]),
            json!({"{env:X}": "y"}),
            json!("a/{file:/etc/passwd}"),
        ] {
            assert_eq!(
                row.check(&reference).unwrap_err(),
                "a value that does not name a file or a variable",
                "{}",
                row.pattern
            );
        }
        match right(row) {
            Some(good) => assert_eq!(row.check(&good), Ok(()), "{} refused {good}", row.pattern),
            None => assert!(row.check(&json!({"A": "b"})).is_err(), "{}", row.pattern),
        }
    }
    assert_eq!(kinds.len(), 16, "every kind is in the table");
    let rpm = row_for(&["provider", "requests_per_minute"]).unwrap();
    assert_eq!(
        rpm.check(&json!(601)).unwrap_err(),
        "a whole number from 0 to 600"
    );
}

/// R9: no row, value or undo reaches `yolo`.
#[test]
fn yolo_is_no_value_of_the_start_mode() {
    let mode = row_for(&["tui", "permission_mode"]).unwrap();
    for bad in ["yolo", "Yolo", "YOLO", " yolo"] {
        assert!(mode.check(&json!(bad)).is_err(), "{bad}");
    }
    for row in ROWS {
        if let Kind::Choice(values) = row.kind {
            assert!(
                !values.iter().any(|v| v.eq_ignore_ascii_case("yolo")),
                "{}",
                row.pattern
            );
        }
    }
    // Q2: Manual and Plan are direct; Accept edits and Auto are confirmed.
    let class = |old: &str, new: &str| mode.class_of(&json!(old), &json!(new));
    assert_eq!(class("auto", "manual"), SettingClass::Direct);
    assert_eq!(class("manual", "plan"), SettingClass::Direct);
    assert_eq!(class("manual", "accept-edits"), SettingClass::Confirmed);
    assert_eq!(class("plan", "auto"), SettingClass::Confirmed);
}

/// `[A4]`, `[A5]`, `[A9]`, `[A10]`, `[A16]`: the direction is computed from the values, and the
/// classes the audit corrected hold.
#[test]
fn the_direction_is_computed_from_the_values() {
    let at = |p: &[&str]| row_for(p).unwrap();
    let class = |p: &[&str], old: Value, new: Value| at(p).class_of(&old, &new);
    use SettingClass::*;
    // [A4]: the isolation is never turned off from the page; on is direct.
    assert_eq!(
        class(&["isolation", "children"], json!("on"), json!("off")),
        Never
    );
    assert_eq!(
        class(&["isolation", "children"], json!("off"), json!("on")),
        Direct
    );
    assert_eq!(
        class(
            &["isolation", "outside"],
            json!(["mcp:a"]),
            json!(["mcp:a", "hook:b"])
        ),
        Never
    );
    assert_eq!(
        class(
            &["isolation", "outside"],
            json!(["mcp:a", "hook:b"]),
            json!(["mcp:a"])
        ),
        Direct
    );
    // [A5]: what names a variable or a key file is never.
    for p in [
        &["provider", "api_key_env"][..],
        &["provider", "env_file"],
        &["providers", "x", "api_key_env"],
        &["forge", "git.example.com", "token_env"],
        &["web", "server", "key_env"],
        &["web", "sources", "s", "key_env"],
        &["provider", "api_key"],
    ] {
        assert_eq!(at(p).class, Never, "{p:?}");
    }
    assert_eq!(at(&["providers", "x", "base_url"]).guard, Guard::EnvKey);
    // [A9]
    let allow = &["web", "allow_domains"][..];
    assert_eq!(
        class(allow, json!(["a.example"]), json!([])),
        Confirmed,
        "the last entry"
    );
    assert_eq!(
        class(
            allow,
            json!(["a.example"]),
            json!(["a.example", "b.example"])
        ),
        Confirmed
    );
    assert_eq!(class(allow, json!([]), json!(["a.example"])), Direct);
    assert_eq!(
        class(
            allow,
            json!(["a.example", "b.example"]),
            json!(["a.example"])
        ),
        Direct
    );
    assert_eq!(
        class(&["web", "enabled"], json!(false), json!(true)),
        Confirmed
    );
    assert_eq!(
        class(&["web", "enabled"], json!(true), json!(false)),
        Direct
    );
    assert_eq!(
        class(&["web", "deny_domains"], json!(["a"]), json!([])),
        Confirmed
    );
    assert_eq!(
        class(&["web", "deny_domains"], json!(["a"]), json!(["a", "b"])),
        Direct
    );
    assert_eq!(class(&["web", "log"], json!(true), json!(false)), Confirmed);
    assert_eq!(
        class(&["verify", "protected"], json!(["a"]), json!([])),
        Confirmed
    );
    assert_eq!(
        class(&["verify", "ignore"], json!([]), json!(["target"])),
        Confirmed
    );
    assert_eq!(
        class(&["verify", "report"], json!(true), json!(false)),
        Confirmed
    );
    assert_eq!(
        class(&["verify", "report"], json!(false), json!(true)),
        Direct
    );
    assert_eq!(
        class(&["extensions", "project"], json!(false), json!(true)),
        Confirmed
    );
    assert_eq!(
        class(&["extensions", "project"], json!(true), json!(false)),
        Direct
    );
    assert_eq!(at(&["hooks", "fmt", "enabled"]).guard, Guard::PreTool);
    assert_eq!(
        class(&["hooks", "fmt", "command"], json!("a"), Value::Null),
        Confirmed,
        "hooks: the host removes the entry"
    );
    // [A10]: raising a cap, "No limit", batch on, explore always.
    let caps = &["subagents", "tokens_per_turn"][..];
    assert_eq!(
        class(caps, json!(200_000), json!(0)),
        Confirmed,
        "0 is no limit"
    );
    assert_eq!(class(caps, json!(0), json!(200_000)), Direct);
    assert_eq!(class(caps, json!(200_000), json!(300_000)), Confirmed);
    assert_eq!(class(caps, json!(200_000), json!(100_000)), Direct);
    assert_eq!(
        class(&["subagents", "parallel"], json!(3), json!(4)),
        Confirmed
    );
    assert_eq!(
        class(&["subagents", "batch"], json!(false), json!(true)),
        Confirmed
    );
    assert_eq!(
        class(&["subagents", "explore"], json!("auto"), json!("on")),
        Confirmed
    );
    assert_eq!(
        class(&["subagents", "explore"], json!("auto"), json!("off")),
        Direct
    );
    assert_eq!(
        class(&["subagents", "explore"], json!("off"), json!("auto")),
        Confirmed
    );
    // [A16]: a value for a name that exists is direct; a new name asks first.
    let env = &["mcp", "files", "environment"][..];
    assert_eq!(class(env, json!({"A": "1"}), json!({"A": "2"})), Direct);
    assert_eq!(
        class(
            env,
            json!({"A": "1"}),
            json!({"A": "1", "NODE_OPTIONS": "x"})
        ),
        Confirmed
    );
    // §9.6: the team, in the direction that shares less.
    assert_eq!(
        class(&["team", "publish"], json!("ask"), json!("auto")),
        Confirmed
    );
    assert_eq!(
        class(&["team", "publish"], json!("auto"), json!("off")),
        Direct
    );
    assert_eq!(
        class(&["team", "chats", "share"], json!("off"), json!("notes")),
        Confirmed
    );
    // TERMINAL-PANE.md §10.4: turning terminals on is confirmed, turning them off is not.
    assert_eq!(
        class(&["terminal", "enabled"], json!(false), json!(true)),
        Confirmed
    );
    assert_eq!(
        class(&["terminal", "enabled"], json!(true), json!(false)),
        Direct
    );
    // SIDEBAR.md §7.4: the folders of this computer, as terminals.
    for (old, new, class_) in [(false, true, Confirmed), (true, false, Direct)] {
        assert_eq!(
            class(&["folders", "browse"], json!(old), json!(new)),
            class_
        );
    }
    // UPDATE.md §7.2: the other way round for the question about a newer version.
    assert_eq!(
        class(&["update", "check"], json!(true), json!(false)),
        Confirmed
    );
    assert_eq!(
        class(&["update", "check"], json!(false), json!(true)),
        Direct
    );
    // [A11]: a forge's certificate and private network only where nobody signed in.
    assert_eq!(
        class(
            &["forge", "git.home.lan", "allow_private"],
            json!(false),
            json!(true)
        ),
        Confirmed
    );
    assert_eq!(
        class(
            &["forge", "git.home.lan", "allow_private"],
            json!(true),
            json!(false)
        ),
        Direct
    );
    assert_eq!(
        class(
            &["forge", "git.home.lan", "ca_file"],
            json!("/a.pem"),
            Value::Null
        ),
        Direct
    );
    assert!(at(&["forge", "git.home.lan", "ca_file"]).weakening);
}

/// `[A9]`: a rule's direction is decided from the rules, with Haecceity's own first.
#[test]
fn a_rule_tightens_only_when_nothing_it_follows_says_never() {
    let rules = row_for(&["permission"]).unwrap();
    let class = |old: Value, new: Value| rules.class_of(&old, &new);
    use SettingClass::*;
    assert_eq!(
        class(Value::Null, json!({"bash": {"rm *": "deny"}})),
        Direct
    );
    assert_eq!(
        class(json!({"bash": {"git *": "allow"}}), Value::Null),
        Direct,
        "an allow removed"
    );
    assert_eq!(
        class(Value::Null, json!({"bash": {"git *": "allow"}})),
        Confirmed
    );
    assert_eq!(
        class(Value::Null, json!({"webfetch": {"*": "ask"}})),
        Direct
    );
    assert_eq!(
        class(
            json!({"bash": {"rm *": "deny"}}),
            json!({"bash": {"rm *": "deny", "*": "ask"}})
        ),
        Confirmed,
        "an ask after a deny of the same tool"
    );
    assert_eq!(
        class(json!({"bash": {"rm *": "deny"}}), Value::Null),
        Confirmed,
        "a deny removed"
    );
    assert_eq!(
        class(
            json!({"bash": {"rm *": "deny"}}),
            json!({"bash": {"rm *": "ask"}})
        ),
        Confirmed,
        "a deny turned into an ask"
    );
    // Haecceity's own rules deny edits of its config files: an ask on edit comes after them.
    assert!(
        crate::default_rules()
            .iter()
            .any(|r| r.action == PermissionAction::Deny || r.action == PermissionAction::Ask)
    );
}

/// Every key has its row in the page: a row is offered, and one of class `never` says its own
/// sentence. Four are not drawn from the table and stay out.
#[test]
fn every_row_is_offered_but_these() {
    let left_out = [
        // Not a setting.
        "version",
        // Typed through `secrets/set`, never `settings/set`.
        "mcp.*.environment",
        "mcp.*.headers",
        // A source's line says whether it has its key; the variable has no row.
        "web.sources.*.key_env",
    ];
    for row in ROWS {
        assert_eq!(
            row.page,
            !left_out.contains(&row.pattern),
            "{}",
            row.pattern
        );
        if row.class == SettingClass::Never {
            assert!(!row.why.is_empty(), "{}", row.pattern);
        }
    }
    let off: Vec<&str> = MAPS.iter().filter(|m| !m.page).map(|m| m.key).collect();
    assert!(off.is_empty(), "{off:?}");
}

/// What this version cannot write is `never` in both directions, a removal too.
#[test]
fn a_blocked_row_is_never_in_every_direction() {
    for path in [
        &["provider", "headers"][..],
        &["providers", "x", "headers"],
        &["lsp", "servers", "ra", "env"],
        &["lsp", "servers", "ra", "initialization"],
        &["team", "board_write"],
        &["forge", "git.home.lan", "tenant"],
        &["mcp", "s", "timeout_ms"],
    ] {
        let row = row_for(path).unwrap();
        let held = json!({"A": "b"});
        assert_eq!(
            row.class_of(&held, &Value::Null),
            SettingClass::Never,
            "{path:?}"
        );
        assert_eq!(
            row.class_of(&Value::Null, &held),
            SettingClass::Never,
            "{path:?}"
        );
    }
}

/// A rule of an agent comes after the general ones: an ask behind a general deny loosens it.
#[test]
fn an_ask_after_a_rule_that_came_before_is_no_tightening() {
    let deny = |permission: &str| PermissionRule {
        permission: permission.to_owned(),
        pattern: "rm *".to_owned(),
        action: PermissionAction::Deny,
    };
    let ask = json!({"bash": {"rm *": "ask"}});
    assert!(rules_tighten_after(&[], &Value::Null, &ask));
    assert!(!rules_tighten_after(&[deny("bash")], &Value::Null, &ask));
    assert!(!rules_tighten_after(&[deny("*")], &Value::Null, &ask));
    assert!(rules_tighten_after(&[deny("edit")], &Value::Null, &ask));
}

/// `[A6]`: for every row, a project file that sets the key is loaded, and what the loader kept
/// is what the row's `project` says. `restrict` rows are loaded twice: the stricter value is
/// kept, the looser one dropped (a list that a project extends has no looser value).
#[test]
fn the_project_column_is_what_the_loader_does() {
    let id = |map: &str| match map {
        "providers" => "custom",
        "models" => "nvidia/m",
        "agent" => "rev",
        "command" => "go",
        "mcp" => "loc",
        "hooks" => "fmt",
        "lsp.servers" => "ra",
        "forge" => "git",
        _ => "src",
    };
    let base = |map: &str, field: &str| match map {
        "mcp" if ["url", "headers"].contains(&field) => {
            json!({"type": "remote", "url": "https://x.example"})
        }
        "mcp" => json!({"type": "local", "command": ["x"]}),
        "hooks" => json!({"event": "post_tool", "command": "true"}),
        "command" => json!({"template": "t"}),
        "providers" => json!({"base_url": "https://x.example"}),
        _ => json!({}),
    };
    let sample = |row: &Row| -> Option<Value> {
        Some(match row.kind {
            Kind::Rules => return None,
            Kind::Map(_) if row.pattern == "tui.keybinds" => json!({"quit": "ctrl+q"}),
            Kind::Map(_)
                if row.pattern.ends_with("options") || row.pattern.ends_with("settings") =>
            {
                json!({"a": "b"})
            }
            Kind::SecretMap(_) => json!({"A": "b"}),
            Kind::Opaque => json!({"a": 1}),
            Kind::List { .. } if row.pattern == "instructions" => json!(["NOTES.md"]),
            Kind::Text(_) if row.pattern == "web.lang" => json!("en"),
            Kind::Path if row.pattern.starts_with("forge") => json!("/ca.pem"),
            Kind::Int { min, .. } if row.pattern == "version" => json!(min),
            _ => right(row).unwrap(),
        })
    };
    let mut checked = 0;
    for row in ROWS {
        let Some(good) = sample(row) else { continue };
        let mut path: Vec<String> = Vec::new();
        let mut map = None;
        for (i, seg) in row.segments().enumerate() {
            if seg == "*" {
                let key = row.segments().take(i).collect::<Vec<_>>().join(".");
                path.push(id(&key).to_owned());
                map = Some(key);
            } else {
                path.push(seg.to_owned());
            }
        }
        let field = row.segments().last().unwrap();
        let kept = |value: &Value| -> bool {
            let tmp = tempfile::tempdir().unwrap();
            let repo = tmp.path().join("repo");
            std::fs::create_dir_all(repo.join(".git")).unwrap();
            std::fs::create_dir_all(tmp.path().join("global")).unwrap();
            let mut doc = json!({});
            let mut at = &mut doc;
            for (i, seg) in path.iter().enumerate() {
                if i + 1 == path.len() {
                    at[seg] = value.clone();
                } else {
                    let entry = map.as_deref().is_some_and(|m| m.split('.').count() == i);
                    if at.get(seg).is_none() {
                        at[seg] = if entry {
                            base(map.as_deref().unwrap(), field)
                        } else {
                            json!({})
                        };
                    }
                    at = &mut at[seg];
                }
            }
            std::fs::write(repo.join("hae.json"), doc.to_string()).unwrap();
            let options = LoadOptions {
                cwd: repo,
                global_dir: Some(tmp.path().join("global")),
                ..LoadOptions::default()
            };
            let loaded = load(&options).unwrap_or_else(|e| panic!("{}: {e}", row.pattern));
            let key = path.join(".");
            loaded
                .layer_of(&key)
                .is_some_and(|l| l.origin == ConfigOrigin::Project)
        };
        let looser = match (row.project, row.kind) {
            (ProjectMay::Restrict, Kind::Bool) => Some(json!(true)),
            (ProjectMay::Restrict, Kind::Int { max, .. }) => Some(json!(max)),
            _ => None,
        };
        match row.project {
            ProjectMay::No => assert!(!kept(&good), "{}: a project set it", row.pattern),
            ProjectMay::Yes | ProjectMay::Trust => {
                assert!(kept(&good), "{}: a project could not set it", row.pattern)
            }
            ProjectMay::Restrict => {
                let stricter = match row.kind {
                    Kind::Bool => json!(false),
                    Kind::Int { min, .. } => json!(min),
                    _ => good.clone(),
                };
                assert!(
                    kept(&stricter),
                    "{}: the stricter value was dropped",
                    row.pattern
                );
                if let Some(looser) = looser {
                    assert!(!kept(&looser), "{}: the looser value was kept", row.pattern);
                }
            }
        }
        checked += 1;
    }
    assert!(checked > 150, "{checked}");
}
