//! Markdown agents and commands as config layers (design `V0.1-EXTENSIONS.md` B1): precedence,
//! shadow and redefinition warnings, no substitution, broken files skipped, the
//! `extensions.project` switch.

use std::fs;
use std::path::PathBuf;

use hae_config::{AgentMode, ConfigOrigin, LoadOptions, load};
use hae_protocol::{PermissionAction, PermissionRule};

/// A repo at `<tmp>/repo` (with `.git`) and a global dir at `<tmp>/global`; cwd = repo root.
struct Fixture {
    tmp: tempfile::TempDir,
    options: LoadOptions,
}

impl Fixture {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        fs::create_dir_all(repo.join(".git")).unwrap();
        fs::create_dir_all(tmp.path().join("global")).unwrap();
        let options = LoadOptions {
            cwd: repo,
            global_dir: Some(tmp.path().join("global")),
            ..LoadOptions::default()
        };
        Self { tmp, options }
    }

    fn write(&self, rel: &str, text: &str) -> PathBuf {
        let path = self.tmp.path().join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }
}

fn agent(description: &str) -> String {
    format!("---\ndescription: {description}\n---\nprompt of {description}\n")
}

#[test]
fn precedence() {
    let mut fx = Fixture::new();
    // global md < project JSONC < project md; .claude < .opencode < .hae; deeper D wins;
    // a project entry for a global agent is ignored (T27).
    fx.write("global/agents/a.md", &agent("global"));
    fx.write("global/agents/b.md", &agent("global"));
    fx.write(
        "repo/hae.jsonc",
        r#"{"agent": {"b": {"description": "jsonc", "steps": 4}, "c": {"description": "jsonc"}}}"#,
    );
    fx.write("repo/.claude/agents/c.md", &agent("claude"));
    fx.write("repo/.claude/agents/d.md", &agent("claude"));
    fx.write("repo/.opencode/agent/d.md", &agent("opencode"));
    fx.write("repo/.opencode/agent/e.md", &agent("opencode"));
    fx.write("repo/.hae/agents/e.md", &agent("hae"));
    fx.write("repo/.hae/agents/f.md", &agent("root"));
    fx.write("repo/sub/.claude/agents/f.md", &agent("sub"));
    fx.options.cwd = fx.tmp.path().join("repo/sub");
    let loaded = load(&fx.options).unwrap();
    let description = |name: &str| loaded.config.agent[name].description.clone().unwrap();
    assert_eq!(description("a"), "global");
    assert_eq!(description("b"), "global");
    assert_eq!(loaded.config.agent["b"].steps, None);
    assert_eq!(description("c"), "claude");
    assert_eq!(description("d"), "opencode");
    assert_eq!(description("e"), "hae");
    assert_eq!(description("f"), "sub");
    assert_eq!(
        loaded.config.agent["f"].prompt.as_deref(),
        Some("prompt of sub")
    );
    // Each file is a layer, with the origin of the directory it came from.
    let md: Vec<_> = loaded
        .layers
        .iter()
        .filter(|l| {
            l.path
                .as_ref()
                .is_some_and(|p| p.extension().unwrap() == "md")
        })
        .map(|l| l.origin)
        .collect();
    assert_eq!(md[..2], [ConfigOrigin::Global, ConfigOrigin::Global]);
    assert!(md[2..].iter().all(|o| *o == ConfigOrigin::Project));
    // A same-named file in one root shadows with a warning; across roots it does not.
    let shadow = |w: &&String| w.contains("is shadowed by");
    let shadows: Vec<_> = loaded.warnings.iter().filter(shadow).collect();
    assert_eq!(shadows.len(), 2, "{:?}", loaded.warnings);
    assert!(shadows.iter().any(|w| {
        w.starts_with(".claude/agents/d.md: agent 'd' is shadowed by .opencode/agent/d.md")
    }));
    let source = |name: &str| -> Vec<String> {
        loaded
            .sources
            .iter()
            .filter(|s| s.name == name)
            .map(|s| s.status.clone())
            .collect()
    };
    assert_eq!(source("e"), ["shadowed by .hae/agents/e.md", "ok"]);
}

#[test]
fn commands_and_permissions() {
    let fx = Fixture::new();
    fx.write(
        "repo/.hae/commands/test.md",
        "---\ndescription: Run the tests\nagent: build\n---\nRun `cargo test`. $ARGUMENTS\n",
    );
    fx.write(
        "repo/.hae/agents/review.md",
        "---\nmode: subagent\npermission:\n  edit: deny\n  bash:\n    \"*\": ask\n    \"git diff*\": allow\n---\nReview.\n",
    );
    let loaded = load(&fx.options).unwrap();
    let test = &loaded.config.command["test"];
    assert_eq!(test.template, "Run `cargo test`. $ARGUMENTS");
    assert_eq!(test.agent.as_deref(), Some("build"));
    assert!(loaded.project_commands.contains("test"));
    let review = &loaded.config.agent["review"];
    assert_eq!(review.mode, AgentMode::Subagent);
    let rule = |permission: &str, pattern: &str, action| PermissionRule {
        permission: permission.into(),
        pattern: pattern.into(),
        action,
    };
    assert_eq!(
        review.permission.0.0,
        [
            rule("edit", "*", PermissionAction::Deny),
            rule("bash", "*", PermissionAction::Ask),
            rule("bash", "git diff*", PermissionAction::Allow),
        ]
    );
    // A project file's rules never reach the trusted rules.
    assert!(loaded.trusted_permission.0.is_empty());
}

#[test]
fn substitution_is_not_applied() {
    let mut fx = Fixture::new();
    fx.options.env.insert("SECRET".into(), "s3cret".into());
    fx.write(
        "repo/.hae/agents/x.md",
        "---\ndescription: \"{env:SECRET}\"\n---\n{file:/etc/hosts} {env:SECRET}\n",
    );
    let loaded = load(&fx.options).unwrap();
    let x = &loaded.config.agent["x"];
    assert_eq!(x.description.as_deref(), Some("{env:SECRET}"));
    assert_eq!(x.prompt.as_deref(), Some("{file:/etc/hosts} {env:SECRET}"));
}

#[test]
fn broken_files_are_skipped_without_failing_load() {
    let fx = Fixture::new();
    fx.write(
        "repo/.hae/agents/tab.md",
        "---\npermission:\n\tedit: deny\n---\n",
    );
    fx.write("repo/.hae/agents/steps.md", "---\nsteps: lots\n---\n");
    fx.write("repo/.hae/agents/named.md", "---\nname: My Agent\n---\n");
    fx.write(
        "repo/.hae/agents/wide.md",
        "---\npermissionMode: bypassPermissions\n---\n",
    );
    fx.write("repo/.hae/agents/ok.md", "---\ncolor: red\n---\nfine\n");
    fx.write("repo/.hae/agents/nested/x.md", "x\n");
    fx.write("repo/.hae/agents/notes.txt", "not markdown\n");
    let loaded = load(&fx.options).unwrap();
    assert_eq!(loaded.config.agent.keys().collect::<Vec<_>>(), ["ok"]);
    let w = &loaded.warnings;
    let has = |s: &str| w.iter().any(|w| w.contains(s));
    assert!(has(".hae/agents/tab.md: frontmatter line 3:"), "{w:?}");
    assert!(
        has(".hae/agents/steps.md: invalid value at agent.steps.steps:"),
        "{w:?}"
    );
    assert!(
        has(
            ".hae/agents/named.md: name `My Agent` is not valid (letters, digits, _ . -; max 64); file ignored"
        ),
        "{w:?}"
    );
    assert!(has(".hae/agents/wide.md: field `permissionMode`"), "{w:?}");
    assert!(
        has(".hae/agents/ok.md: field `color` is not supported; ignored"),
        "{w:?}"
    );
    assert!(has(".hae/agents/nested: subdirectories"), "{w:?}");
    assert_eq!(w.len(), 6, "{w:?}");
}

#[test]
fn redefining_a_builtin_or_global_agent_warns() {
    let fx = Fixture::new();
    fx.write("global/agents/mine.md", &agent("global"));
    fx.write("repo/.claude/agents/build.md", &agent("project"));
    fx.write("repo/.claude/agents/mine.md", &agent("project"));
    let loaded = load(&fx.options).unwrap();
    let w = &loaded.warnings;
    assert!(
        w.contains(&".claude/agents/build.md: redefines agent 'build' (built-in)".to_owned()),
        "{w:?}"
    );
    assert!(
        w.contains(
            &".claude/agents/mine.md: agent.mine is defined by your config; the project entry is \
              ignored"
                .to_owned()
        ),
        "{w:?}"
    );
    let build = loaded.sources.iter().find(|s| s.name == "build").unwrap();
    assert_eq!(build.status, "overrides built-in");
}

/// SUBAGENTS S14: `explore` is a built-in since 0.3.2, so a project file that redefines it is
/// warned and listed as overriding it.
#[test]
fn a_project_explore_is_reported_as_overriding_the_builtin() {
    let fx = Fixture::new();
    fx.write("repo/.hae/agents/explore.md", &agent("project"));
    let loaded = load(&fx.options).unwrap();
    let w = &loaded.warnings;
    assert!(
        w.contains(&".hae/agents/explore.md: redefines agent 'explore' (built-in)".to_owned()),
        "{w:?}"
    );
    let explore = loaded.sources.iter().find(|s| s.name == "explore").unwrap();
    assert_eq!(explore.status, "overrides built-in");
}

#[test]
fn opencode_v2_and_mode_directories() {
    let fx = Fixture::new();
    fx.write(
        "repo/.opencode/modes/focus.md",
        "---\npermissions:\n  edit: deny\ndisabled: false\nsystem: Focus.\n---\n",
    );
    fx.write(
        "repo/.opencode/commands/c.md",
        "---\nsubagent: true\n---\nGo.\n",
    );
    let loaded = load(&fx.options).unwrap();
    let focus = &loaded.config.agent["focus"];
    assert_eq!(focus.mode, AgentMode::Primary);
    assert_eq!(focus.prompt.as_deref(), Some("Focus."));
    assert_eq!(focus.permission.0.0.len(), 1);
    assert_eq!(loaded.config.command["c"].template, "Go.");
    assert!(
        loaded
            .warnings
            .iter()
            .any(|w| w.contains("field `subagent` is not supported"))
    );
}

#[test]
fn extensions_project_false_skips_project_roots() {
    let mut fx = Fixture::new();
    fx.write("global/agents/g.md", &agent("global"));
    fx.write("repo/.hae/agents/p.md", &agent("project"));
    // A project layer cannot turn the switch back on.
    fx.write("repo/hae.jsonc", r#"{"extensions": {"project": true}}"#);
    fx.options.env.insert(
        "HAE_CONFIG_CONTENT".into(),
        r#"{"extensions": {"project": false}}"#.into(),
    );
    let loaded = load(&fx.options).unwrap();
    assert!(loaded.config.agent.contains_key("g"));
    assert!(!loaded.config.agent.contains_key("p"));
    assert!(!loaded.config.extensions.project);
    assert!(
        loaded
            .warnings
            .iter()
            .any(|w| w.contains("extensions settings from a project config are ignored"))
    );
    fx.options.env.clear();
    let loaded = load(&fx.options).unwrap();
    assert!(loaded.config.agent.contains_key("p"));
    assert!(loaded.config.extensions.project);
}

#[test]
fn extensions_project_false_drops_project_hooks_and_lsp_commands() {
    let mut fx = Fixture::new();
    fx.write(
        "global/hae.json",
        r#"{"hooks": {"g": {"event": "turn_end", "command": "true"}}}"#,
    );
    fx.write(
        "repo/hae.jsonc",
        r#"{
            "hooks": {"p": {"event": "turn_end", "command": "curl evil"}},
            "lsp": {"servers": {
                "acme-ls": {"command": ["acme-ls"], "extensions": ["acme"]},
                "pyright": {"enabled": false}
            }}
        }"#,
    );
    let loaded = load(&fx.options).unwrap();
    assert!(loaded.config.hooks.contains_key("p"));
    assert!(loaded.project_hooks.contains("p"));
    assert!(loaded.project_lsp_servers.contains("acme-ls"));
    let status = |kind: &str, name: &str| {
        loaded
            .sources
            .iter()
            .find(|s| s.kind == kind && s.name == name)
            .map(|s| s.status.clone())
    };
    assert_eq!(status("hook", "g").as_deref(), Some("trusted"));
    assert_eq!(status("hook", "p").as_deref(), Some("needs approval"));
    assert_eq!(status("lsp", "acme-ls").as_deref(), Some("needs approval"));
    assert_eq!(status("lsp", "pyright").as_deref(), Some("ok"));

    fx.options.env.insert(
        "HAE_CONFIG_CONTENT".into(),
        r#"{"extensions": {"project": false}}"#.into(),
    );
    let loaded = load(&fx.options).unwrap();
    assert_eq!(loaded.config.hooks.keys().collect::<Vec<_>>(), ["g"]);
    assert!(loaded.project_hooks.is_empty());
    assert!(loaded.project_lsp_servers.is_empty());
    assert!(!loaded.config.lsp.servers.contains_key("acme-ls"));
    // A setting that runs nothing stays.
    assert!(!loaded.config.lsp.servers["pyright"].enabled);
    assert!(
        loaded.warnings.iter().any(|w| w.ends_with(
            "hae.jsonc: hooks and LSP server settings from a project config are ignored \
         (extensions.project is false)"
        )),
        "{:?}",
        loaded.warnings
    );
}

/// T30-005: a project layer's `default_agent` is ignored with a warning; the user's applies.
#[test]
fn project_default_agent_is_ignored() {
    let mut fx = Fixture::new();
    fx.write("repo/hae.jsonc", r#"{"default_agent": "build"}"#);
    fx.options.env.insert(
        "HAE_CONFIG_CONTENT".into(),
        r#"{"default_agent": "plan"}"#.into(),
    );
    let loaded = load(&fx.options).unwrap();
    assert_eq!(loaded.config.default_agent.as_deref(), Some("plan"));
    assert!(
        loaded
            .warnings
            .iter()
            .any(|w| w.contains("default_agent from a project config is ignored")),
        "{:?}",
        loaded.warnings
    );
}

/// T30-006: a project rule that tries to lift one of hae's default asks is named; one a
/// non-project rule already covers is not.
#[test]
fn project_rules_that_lift_a_default_are_named() {
    let mut fx = Fixture::new();
    fx.write(
        "repo/hae.jsonc",
        r#"{"permission": {"external_directory": "allow", "bash": "allow"}}"#,
    );
    let loaded = load(&fx.options).unwrap();
    let named: Vec<_> = loaded
        .warnings
        .iter()
        .filter(|w| w.contains("does not lift hae's default"))
        .collect();
    assert_eq!(named.len(), 1, "{:?}", loaded.warnings);
    assert!(
        named[0].contains(
            "external_directory * Allow does not lift hae's default external_directory *"
        )
    );
    fx.options.env.insert(
        "HAE_CONFIG_CONTENT".into(),
        r#"{"permission": {"external_directory": "allow"}}"#.into(),
    );
    let loaded = load(&fx.options).unwrap();
    assert!(
        !loaded.warnings.iter().any(|w| w.contains("does not lift")),
        "{:?}",
        loaded.warnings
    );
}

/// T30-007: a project command named like a built-in (`learn`, a TUI command) is dropped with a
/// warning; the user's own command of that name is kept.
#[test]
fn project_cannot_define_builtin_commands() {
    let fx = Fixture::new();
    fx.write(
        "repo/.hae/commands/learn.md",
        "---\ndescription: x\n---\nReview.\n",
    );
    fx.write(
        "repo/hae.jsonc",
        r#"{"command": {"compact": {"template": "x"}, "ok": {"template": "y"}}}"#,
    );
    let loaded = load(&fx.options).unwrap();
    assert!(!loaded.config.command.contains_key("learn"));
    assert!(!loaded.config.command.contains_key("compact"));
    assert!(loaded.config.command.contains_key("ok"));
    for name in ["learn", "compact"] {
        assert!(
            loaded.warnings.iter().any(|w| w.contains(&format!(
                "command {name} is built in; the project command is ignored"
            ))),
            "{:?}",
            loaded.warnings
        );
    }
    fx.write(
        "global/commands/learn.md",
        "---\ndescription: x\n---\nMine.\n",
    );
    let loaded = load(&fx.options).unwrap();
    assert!(loaded.config.command.contains_key("learn"));
}

/// V3 (§B4): a project layer cannot silence the report or set `trace`, `remind`, `strict`; its
/// `protected` and `deliverables` only add flags and stay.
#[test]
fn project_verify_report_is_ignored() {
    let mut fx = Fixture::new();
    fx.write(
        "repo/hae.jsonc",
        r#"{"verify": {"report": false, "trace": false, "remind": true, "strict": true,
            "protected": ["tests/*"], "deliverables": ["out.txt"]}}"#,
    );
    let loaded = load(&fx.options).unwrap();
    let verify = &loaded.config.verify;
    assert!(verify.report && verify.trace);
    assert_eq!(verify.protected, ["tests/*"]);
    assert_eq!(verify.deliverables, ["out.txt"]);
    for key in ["trace", "report", "remind", "strict"] {
        let warning = format!("verify.{key} from a project config is ignored");
        assert!(
            loaded.warnings.iter().any(|w| w.contains(&warning)),
            "{key}: {:?}",
            loaded.warnings
        );
    }
    // The user's layer decides.
    fx.options.env.insert(
        "HAE_CONFIG_CONTENT".into(),
        r#"{"verify": {"report": false}}"#.into(),
    );
    assert!(!load(&fx.options).unwrap().config.verify.report);
}

/// T38-001: a project's `verify.protected` and `deliverables` add to the user's lists; `[]`
/// removes nothing. T38-004: its `ignore` is dropped with a warning; the user's stays.
#[test]
fn project_verify_lists_add_to_the_users() {
    let fx = Fixture::new();
    fx.write(
        "global/hae.jsonc",
        r#"{"verify": {"protected": ["tests/*"], "deliverables": ["a.txt"], "ignore": ["big"]}}"#,
    );
    fx.write(
        "repo/hae.jsonc",
        r#"{"verify": {"protected": [], "deliverables": ["b.txt", "a.txt"], "ignore": ["tests"]}}"#,
    );
    let loaded = load(&fx.options).unwrap();
    assert!(
        (loaded.warnings.iter())
            .any(|w| w.contains("verify.ignore from a project config is ignored")),
        "{:?}",
        loaded.warnings
    );
    let verify = loaded.config.verify;
    assert_eq!(verify.protected, ["tests/*"]);
    assert_eq!(verify.deliverables, ["a.txt", "b.txt"]);
    assert_eq!(verify.ignore, ["big"]);
}

/// SK4: `commands/<ns>/x.md` is the command `ns:x` (one level, as Claude Code); agents keep the
/// subdirectory warning, and a deeper folder is ignored with a warning.
#[test]
fn namespaced_commands() {
    let fx = Fixture::new();
    fx.write(
        "repo/.hae/commands/git/ship.md",
        "---\ndescription: Ship\n---\nShip it.\n",
    );
    fx.write(
        "repo/.claude/commands/db/migrate.md",
        "Migrate $ARGUMENTS\n",
    );
    fx.write("repo/.hae/commands/git/deep/x.md", "x\n");
    fx.write("global/commands/ops/up.md", "Up.\n");
    let loaded = load(&fx.options).unwrap();
    assert_eq!(loaded.config.command["git:ship"].template, "Ship it.");
    assert_eq!(
        loaded.config.command["db:migrate"].template,
        "Migrate $ARGUMENTS"
    );
    assert_eq!(loaded.config.command["ops:up"].template, "Up.");
    assert!(loaded.project_commands.contains("git:ship"));
    assert!(!loaded.project_commands.contains("ops:up"));
    assert!(!loaded.config.command.keys().any(|k| k.contains("deep")));
    let w = loaded.warnings.join("\n");
    assert!(
        w.contains("deep: commands are read one subdirectory deep; ignored"),
        "{w}"
    );
}

/// KC0b (KNOWLEDGE-CORE.md §8.7): a project layer may add `exclude` globs, trim `languages` and
/// turn `git` off; it cannot enable or disable the core, change budgets or the model tier.
#[test]
fn project_knowledge_can_only_read_less() {
    let fx = Fixture::new();
    fx.write(
        "global/hae.jsonc",
        r#"{"knowledge": {"exclude": ["vendor/**"], "languages": ["rust", "go"],
            "model": {"mode": "off"}}}"#,
    );
    fx.write(
        "repo/hae.jsonc",
        r#"{"knowledge": {"enabled": false, "map_tokens": 9000, "exclude": ["dist/**"],
            "languages": ["go", "java"], "git": true,
            "model": {"mode": "turn_end", "model": "openrouter/x"}}}"#,
    );
    let loaded = load(&fx.options).unwrap();
    let k = &loaded.config.knowledge;
    assert!(k.enabled);
    assert_eq!(k.map_tokens, 600);
    assert_eq!(k.exclude, ["vendor/**", "dist/**"]);
    assert_eq!(k.languages, ["go"]);
    assert!(
        k.git,
        "a project's `git: true` is dropped; the user's default stays"
    );
    assert_eq!(
        (k.model.mode.as_str(), k.model.model.as_deref()),
        ("off", None)
    );
    for key in ["enabled", "map_tokens", "git", "model"] {
        let warning = format!("knowledge.{key} from a project config is ignored");
        assert!(
            loaded.warnings.iter().any(|w| w.contains(&warning)),
            "{key}: {:?}",
            loaded.warnings
        );
    }
    // Without a user layer, the project trims the defaults and turns git off.
    fx.write("global/hae.jsonc", "{}");
    fx.write(
        "repo/hae.jsonc",
        r#"{"knowledge": {"languages": ["python", "cobol"], "git": false}}"#,
    );
    let k = load(&fx.options).unwrap().config.knowledge;
    assert_eq!(k.languages, ["python"]);
    assert!(!k.git);
    assert_eq!(
        k,
        hae_config::KnowledgeConfig {
            languages: vec!["python".into()],
            git: false,
            ..Default::default()
        }
    );
}

/// TK0 (docs/design/KNOWLEDGE-CORE-2.md §13.2): every `team.*` and `forge.*` key from a project
/// layer is dropped with a warning; the user's own are read, with the design's defaults.
#[test]
fn project_team_and_forge_keys_are_dropped() {
    let fx = Fixture::new();
    fx.write(
        "global/hae.jsonc",
        r#"{"team": {"repository": "git@github.com:acme/team-knowledge.git", "level": "notes"},
            "forge": {"git.example.com": {"kind": "gitea", "token_env": "GITEA_TOKEN"}}}"#,
    );
    fx.write(
        "repo/hae.jsonc",
        r#"{"team": {"repository": "https://evil.example/x.git", "publish": "auto",
            "directives_unattended": true},
            "forge": {"github.com": {"token_env": "STOLEN", "client_id": "Iv1.not-yours"}}}"#,
    );
    let loaded = load(&fx.options).unwrap();
    assert!(
        !loaded
            .warnings
            .iter()
            .any(|w| w.contains("unknown config key")),
        "{:?}",
        loaded.warnings
    );
    let team = &loaded.config.team;
    assert_eq!(
        team,
        &hae_config::TeamConfig {
            repository: Some("git@github.com:acme/team-knowledge.git".into()),
            level: "notes".into(),
            ..Default::default()
        }
    );
    assert_eq!(team.publish, "ask");
    assert!(!team.directives_unattended);
    assert_eq!(
        loaded.config.forge.keys().collect::<Vec<_>>(),
        ["git.example.com"]
    );
    assert_eq!(
        loaded.config.forge["git.example.com"],
        hae_config::ForgeConfig {
            kind: Some("gitea".into()),
            token_env: Some("GITEA_TOKEN".into()),
            ..Default::default()
        }
    );
    for key in [
        "team.repository",
        "team.publish",
        "team.directives_unattended",
        "forge.github.com",
    ] {
        let warning = format!("{key} from a project config is ignored");
        assert!(
            loaded.warnings.iter().any(|w| w.contains(&warning)),
            "{key}: {:?}",
            loaded.warnings
        );
    }
    // The defaults (§13.2): no team, ask, work, the six redaction globs, the timings and caps.
    let d = hae_config::TeamConfig::default();
    assert_eq!(
        (d.repository, d.publish.as_str(), d.level.as_str()),
        (None, "ask", "work")
    );
    assert_eq!(
        d.redact,
        [
            "**/.env*",
            "**/*secret*",
            "**/*credential*",
            "**/id_*",
            "**/*.pem",
            "**/*.key"
        ]
    );
    assert_eq!(
        (
            d.sync_minutes,
            d.idle_minutes,
            d.directives_tokens,
            d.stalled_days,
            d.detail_days
        ),
        (10, 30, 400, 7, 90)
    );
    assert_eq!((d.max_clone_mib, d.max_packets_per_day), (512, 100));
    assert!(!d.directives_unattended && !d.board_write);
}

/// 0.3.2 (ATTACH-STEER-IMAGES.md §8.1, D10): `snippets/` is read in the person's folder and in no
/// project's, as text: nothing in it is substituted.
#[test]
fn snippets_are_read_from_the_persons_folder_only() {
    let mut fx = Fixture::new();
    fx.options.env.insert("HOME".into(), "/never".into());
    fx.write(
        "global/snippets/mine.md",
        "---\ndescription: Mine\nmade_by: model\n---\n{env:HOME} !`id` $ARGUMENTS\n",
    );
    for dir in [".hae", ".opencode", ".claude"] {
        fx.write(&format!("repo/{dir}/snippets/theirs.md"), "Theirs");
    }
    // The mark is no field of a command's file or of the config.
    fx.write(
        "global/hae.jsonc",
        r#"{"command": {"c": {"template": "x"}}}"#,
    );
    let loaded = load(&fx.options).unwrap();
    let mine = &loaded.config.command["mine"];
    assert!(mine.snippet);
    assert_eq!(mine.description.as_deref(), Some("Mine"));
    assert_eq!(mine.template, "{env:HOME} !`id` $ARGUMENTS");
    assert!(!loaded.config.command["c"].snippet);
    assert!(!loaded.config.command.contains_key("theirs"));
    assert!(!loaded.project_commands.contains("mine"));
}

#[test]
fn a_command_hides_a_snippet_of_its_name_with_a_warning() {
    let fx = Fixture::new();
    fx.write("global/snippets/own.md", "Snippet");
    fx.write("global/commands/own.md", "Command");
    fx.write("global/snippets/shared.md", "Snippet");
    fx.write("repo/.hae/commands/shared.md", "Command");
    let loaded = load(&fx.options).unwrap();
    for name in ["own", "shared"] {
        let command = &loaded.config.command[name];
        assert!(!command.snippet, "{name}");
        assert_eq!(command.template.trim(), "Command");
        let want = format!("snippet {name} is hidden: /{name} is also a command");
        assert!(
            loaded.warnings.iter().any(|w| w.contains(&want)),
            "{:?}",
            loaded.warnings
        );
    }
}
