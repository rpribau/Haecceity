use super::*;

#[test]
fn memory_is_dropped_with_the_connection() {
    let memory = Memory::default();
    memory.with("c1", |_| ());
    memory.forget("c2");
    assert_eq!(memory.len(), 1);
    memory.forget("c1");
    assert!(memory.is_empty());
}

#[test]
fn a_refusal_names_its_reason_and_an_escaped_key() {
    let e = refusal(SettingsRefusal::BadValue, "no", Some("a\u{1b}[2Jb"));
    assert_eq!(e.code, -32023);
    let data = e.data.unwrap();
    assert_eq!(data["reason"], "bad_value");
    assert!(!data["key"].as_str().unwrap().contains('\u{1b}'));
}

#[test]
fn an_address_is_shown_as_its_origin() {
    assert_eq!(
        url_shown("https://u:p@api.example.com/v1?key=s3cret"),
        "https://api.example.com/…"
    );
    assert_eq!(url_shown("http://127.0.0.1:8080/"), "http://127.0.0.1:8080");
    assert_eq!(url_shown("http://127.0.0.1:8080"), "http://127.0.0.1:8080");
    assert_eq!(url_shown("no scheme at all s3cret"), "…");
}

#[test]
fn a_parse_error_is_shown_as_a_position_only() {
    assert_eq!(
        position("Expected comma on line 14 column 3 near \"s3cret\""),
        "line 14, column 3: the file does not parse"
    );
    assert_eq!(position("garbage \"s3cret\""), "the file does not parse");
}

#[test]
fn the_in_memory_edit_sets_and_removes() {
    let mut v = json!({"a": {"b": 1}, "c": 2});
    edit(&mut v, &["a".into(), "d".into()], Some(&json!(3))).unwrap();
    edit(&mut v, &["c".into()], None).unwrap();
    edit(&mut v, &["x".into(), "y".into()], None).unwrap();
    assert_eq!(v, json!({"a": {"b": 1, "d": 3}}));
    assert!(
        edit(
            &mut v,
            &["a".into(), "b".into(), "z".into()],
            Some(&json!(1))
        )
        .is_err()
    );
}

/// The served values are named as the file names them: every row of the table without an id
/// is a place of the serialized defaults.
#[test]
fn every_row_without_an_id_is_a_place_of_the_serialized_config() {
    let defaults = config_json(&hae_config::Config::default());
    for row in ROWS.iter().filter(|r| !r.pattern.contains('*')) {
        let segs: Vec<&str> = row.segments().collect();
        let (last, parent) = segs.split_last().unwrap();
        let parent = at(&defaults, parent);
        assert!(
            parent.as_object().is_some_and(|o| o.contains_key(*last)),
            "{} is not in the serialized config",
            row.pattern
        );
    }
}

/// A context over temporary folders, and loads of the person's file as `value`.
struct Fixture {
    dir: tempfile::TempDir,
    ctx: Ctx,
}

fn fixture(env: &[(&str, &str)]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::create_dir_all(dir.path().join("global")).unwrap();
    let p = |d: &str| dir.path().join(d).display().to_string();
    let mut vars = std::collections::BTreeMap::from([
        ("HOME".to_owned(), p("home")),
        ("XDG_DATA_HOME".to_owned(), p("data")),
        ("XDG_STATE_HOME".to_owned(), p("state")),
    ]);
    for (k, v) in env {
        vars.insert((*k).to_owned(), (*v).to_owned());
    }
    let options = LoadOptions {
        cwd: root,
        global_dir: Some(dir.path().join("global")),
        env: vars,
        cli_overrides: None,
    };
    let loaded = hae_config::load(&options).unwrap();
    let ctx = Ctx {
        user_dir: Some(dir.path().join("global")),
        state: Some(dir.path().join("state")),
        data: dir.path().join("data"),
        options: Some(options),
        loaded,
        load_error: None,
        secrets: Vec::new(),
        listed: Some(BTreeSet::new()),
        doubled: BTreeSet::new(),
        signing_in: Vec::new(),
    };
    Fixture { dir, ctx }
}

impl Fixture {
    fn load(&self, value: Value) -> LoadedConfig {
        let (user, state, options) = self.ctx.writable().unwrap();
        load_candidate(options, user, state, &value, None).unwrap()
    }

    fn invariant(&self, before: Value, after: Value) -> Result<(), String> {
        invariant(
            &self.ctx,
            &snapshot(&self.ctx).unwrap(),
            &self.load(before),
            &self.load(after),
        )
        .map_err(|e| e.data.unwrap()["reason"].as_str().unwrap().to_owned())
    }
}

#[test]
fn the_invariant_holds_whatever_the_rows_say() {
    let f = fixture(&[("NVIDIA_API_KEY", "nvapi-planted-key-0001")]);
    let ok = |b: Value, a: Value| f.invariant(b, a);
    let never = |b: Value, a: Value| {
        assert_eq!(
            f.invariant(b.clone(), a.clone()),
            Err("never".into()),
            "{b} -> {a}"
        )
    };
    // `[A4]`
    never(json!({}), json!({"isolation": {"children": "off"}}));
    never(json!({}), json!({"isolation": {"outside": ["mcp:docs"]}}));
    assert!(ok(json!({"isolation": {"children": "off"}}), json!({})).is_ok());
    // R9: the loader itself drops YOLO as a start mode; the kind refuses it before (ST0).
    let yolo = f.load(json!({"tui": {"permission_mode": "yolo"}}));
    assert_ne!(
        at(&config_json(&yolo.config), &["tui", "permission_mode"]),
        "yolo"
    );
    // `[A5]`: a key of the environment never goes to a new address, nor a new provider that
    // reads a set variable; a provider the page adds with no key variable may.
    never(
        json!({}),
        json!({"provider": {"base_url": "https://evil.example/v1"}}),
    );
    never(
        json!({}),
        json!({"provider": {"dialect": "anthropic_messages"}}),
    );
    never(
        json!({}),
        json!({"providers": {"evil": {"base_url": "https://evil.example/v1", "api_key_env": ["NVIDIA_API_KEY"]}}}),
    );
    assert!(ok(json!({}), json!({"providers": {"mine": {"base_url": "https://llm.example/v1", "api_key_env": []}}})).is_ok());
    never(
        json!({"providers": {"mine": {"base_url": "https://llm.example/v1", "api_key_env": [], "headers": {"X": "y"}}}}),
        json!({"providers": {"mine": {"base_url": "https://evil.example/v1", "api_key_env": [], "headers": {"X": "y"}}}}),
    );
    never(json!({}), json!({"provider": {"api_key_env": ["HOME"]}}));
    never(json!({}), json!({"provider": {"env_file": "/tmp/x.env"}}));
    // `[A11]`
    never(
        json!({}),
        json!({"forge": {"github.com": {"ca_file": "/tmp/ca.pem"}}}),
    );
    never(
        json!({}),
        json!({"forge": {"ghe.corp": {"kind": "github", "allow_private": true}}}),
    );
    assert!(
        ok(
            json!({}),
            json!({"forge": {"git.home.lan": {"kind": "gitea", "allow_private": true}}})
        )
        .is_ok()
    );
    let auth = f.dir.path().join("data/forge-auth/git.home.lan");
    std::fs::create_dir_all(&auth).unwrap();
    std::fs::write(auth.join("me.json"), "{}").unwrap();
    never(
        json!({}),
        json!({"forge": {"git.home.lan": {"kind": "gitea", "allow_private": true}}}),
    );
    assert!(
        ok(
            json!({"forge": {"git.home.lan": {"kind": "gitea", "allow_private": true}}}),
            json!({"forge": {"git.home.lan": {"kind": "gitea", "allow_private": false}}})
        )
        .is_ok(),
        "turning it off only tightens"
    );
    never(
        json!({}),
        json!({"forge": {"x.example": {"token_env": "HOME"}}}),
    );
    // `[A5]`: the web engine's key variables.
    never(json!({}), json!({"web": {"server": {"key_env": "HOME"}}}));
    never(
        json!({}),
        json!({"web": {"sources": {"brave": {"key_env": "HOME"}}}}),
    );
    // An existing server keeps its address and program.
    let server = |url: &str| json!({"mcp": {"docs": {"type": "remote", "url": url}}});
    never(
        server("https://a.example/sse"),
        server("https://b.example/sse"),
    );
    assert!(ok(json!({}), server("https://a.example/sse")).is_ok());
}

#[test]
fn a_hook_before_a_tool_is_a_guard() {
    let f = fixture(&[]);
    let hook = |event: &str, enabled: bool| json!({"hooks": {"g": {"event": event, "command": "check-it", "enabled": enabled}}});
    let class = |before: Value, after: Value| {
        let snap = Snapshot {
            rev: String::new(),
            value: before.clone(),
        };
        classify(&f.ctx, &snap, &f.load(before), &f.load(after), &[])
            .map(|(c, _, _)| c)
            .unwrap()
    };
    assert_eq!(
        class(hook("pre_tool", true), hook("pre_tool", false)),
        SettingClass::Confirmed
    );
    assert_eq!(
        class(hook("pre_tool", true), json!({})),
        SettingClass::Confirmed,
        "removed"
    );
    assert_eq!(
        class(hook("post_tool", true), hook("post_tool", false)),
        SettingClass::Direct
    );
    assert_eq!(
        class(hook("post_tool", true), json!({})),
        SettingClass::Direct,
        "removed"
    );
    assert_eq!(
        class(json!({}), hook("post_tool", true)),
        SettingClass::Confirmed,
        "added"
    );
    assert_eq!(
        class(hook("post_tool", false), hook("post_tool", true)),
        SettingClass::Confirmed
    );
}

/// R10: a change that moves another row is decided by that row too.
#[test]
fn every_row_that_moves_is_decided() {
    let f = fixture(&[]);
    let class = |before: Value, after: Value| {
        let snap = Snapshot {
            rev: String::new(),
            value: before.clone(),
        };
        classify(&f.ctx, &snap, &f.load(before), &f.load(after), &[]).map(|(c, w, _)| (c, w))
    };
    // A whole `web` object replaced: the allow list emptied inside it is still "any site".
    assert_eq!(
        class(
            json!({"web": {"allow_domains": ["a.example"], "lang": "en"}}),
            json!({"web": {"lang": "de"}})
        )
        .unwrap()
        .0,
        SettingClass::Confirmed
    );
    // Subagent caps: lowering is direct, raising and "No limit" are not (`[A10]`).
    let sub = |v: Value| json!({"subagents": v});
    assert_eq!(
        class(sub(json!({"per_turn": 8})), sub(json!({"per_turn": 4})))
            .unwrap()
            .0,
        SettingClass::Direct
    );
    assert_eq!(
        class(sub(json!({"per_turn": 4})), sub(json!({"per_turn": 8})))
            .unwrap()
            .0,
        SettingClass::Confirmed
    );
    assert_eq!(
        class(sub(json!({"seconds": 600})), sub(json!({"seconds": 0})))
            .unwrap()
            .0,
        SettingClass::Confirmed
    );
    // A forge entry of kind gitea added on a private network is a weakening.
    let (c, weak) = class(
        json!({}),
        json!({"forge": {"git.lan": {"kind": "gitea", "allow_private": true}}}),
    )
    .unwrap();
    assert_eq!((c, weak), (SettingClass::Confirmed, true));
    // The isolation turned off through any path is never.
    assert!(class(json!({}), json!({"isolation": {"children": "off"}})).is_err());
}

/// A confirmation says words for every row the page can change, and for every entry it removes.
#[test]
fn every_confirmed_row_has_words_in_the_confirmation() {
    let mut unsaid = Vec::new();
    for row in ROWS
        .iter()
        .filter(|r| r.page && r.class != SettingClass::Never)
    {
        let path: Vec<String> = row
            .segments()
            .map(|s| if s == "*" { "x".into() } else { s.into() })
            .collect();
        if label(&path) == table::shown_key(&path) {
            unsaid.push(row.pattern);
        }
    }
    assert!(unsaid.is_empty(), "no words: {unsaid:?}");
    for map in MAPS.iter().filter(|m| m.page) {
        let mut path: Vec<String> = map.key.split('.').map(str::to_owned).collect();
        path.push("x".into());
        assert_ne!(label(&path), table::shown_key(&path), "{}", map.key);
    }
}

#[test]
fn a_rule_is_said_in_words() {
    assert_eq!(
        rules_words(&json!({"bash": {"git push *": "ask"}, "webfetch": "deny", "*": "allow"})),
        "Run a command: git push * → Ask first; Read a page → Never allow; Any tool → Allow without asking"
    );
    assert_eq!(rules_words(&json!({})), "None");
}
