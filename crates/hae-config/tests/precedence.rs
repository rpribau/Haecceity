//! The one ordering of design `V0.1-EXTENSIONS.md` C3: plugins, JSONC layers, markdown files
//! and skill roots, lowest precedence first, as `load` applies them.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use hae_config::{LoadOptions, LoadedConfig, load};
use serde_json::json;

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// A plugin in `dir` named `name` with an agent `a` and a skill `s`.
fn plugin(dir: &Path, name: &str) {
    write(
        &dir.join("plugin.jsonc"),
        &json!({"name": name}).to_string(),
    );
    write(&dir.join("agents/a.md"), &format!("{name} prompt\n"));
    write(
        &dir.join("skills/s/SKILL.md"),
        &format!("---\ndescription: {name}\n---\nx\n"),
    );
}

/// Every place that can define agent `a` and skill `s` defines them: a global plugin, the
/// global JSONC and markdown, a project plugin, a plugin the project JSONC lists, the project
/// JSONC and markdown, a plugin `HAE_CONFIG_CONTENT` lists, and that layer itself.
fn everything() -> (tempfile::TempDir, LoadedConfig) {
    let tmp = tempfile::tempdir().unwrap();
    let (g, repo) = (tmp.path().join("global"), tmp.path().join("repo"));
    fs::create_dir_all(repo.join(".git")).unwrap();
    plugin(&g.join("plugins/gp"), "gp");
    write(
        &g.join("hae.jsonc"),
        r#"{"agent": {"a": {"prompt": "global jsonc"}}}"#,
    );
    write(&g.join("agents/a.md"), "global md\n");
    write(
        &g.join("skills/s/SKILL.md"),
        "---\ndescription: g\n---\nx\n",
    );
    plugin(&repo.join(".hae/plugins/dp"), "dp");
    plugin(&repo.join("vendor/lp"), "lp");
    write(
        &repo.join("hae.jsonc"),
        r#"{"plugins": {"paths": ["vendor/lp"]}, "agent": {"a": {"prompt": "project jsonc"}},
            "skills": {"paths": ["extra"]}}"#,
    );
    write(&repo.join(".claude/agents/a.md"), "claude md\n");
    write(&repo.join(".hae/agents/a.md"), "project md\n");
    write(
        &repo.join(".claude/skills/s/SKILL.md"),
        "---\ndescription: claude\n---\nx\n",
    );
    write(
        &repo.join(".hae/skills/s/SKILL.md"),
        "---\ndescription: hae\n---\nx\n",
    );
    write(
        &repo.join("extra/s/SKILL.md"),
        "---\ndescription: skills.paths\n---\nx\n",
    );
    plugin(&tmp.path().join("cp"), "cp");
    let content = json!({
        "plugins": {"paths": [tmp.path().join("cp")]},
        "agent": {"a": {"prompt": "content"}}
    });
    let loaded = load(&LoadOptions {
        cwd: repo,
        global_dir: Some(g),
        env: BTreeMap::from([("HAE_CONFIG_CONTENT".into(), content.to_string())]),
        cli_overrides: None,
    })
    .unwrap();
    (tmp, loaded)
}

/// `(source, plugin)` of each row of `kind` `a`/`s`, in the order applied.
fn rows(loaded: &LoadedConfig, kind: &str) -> Vec<(String, Option<String>)> {
    let root = &loaded.project_root;
    loaded
        .sources
        .iter()
        .filter(|s| s.kind == kind)
        .map(|s| {
            let path = s.path.as_ref().map_or_else(
                || format!("{:?}", s.origin),
                |p| {
                    let p = p.strip_prefix(root.parent().unwrap()).unwrap_or(p);
                    p.display().to_string()
                },
            );
            (path, s.plugin.clone())
        })
        .collect()
}

fn row(path: &str, plugin: Option<&str>) -> (String, Option<String>) {
    (path.to_owned(), plugin.map(str::to_owned))
}

#[test]
fn layers_in_one_order() {
    let (_tmp, loaded) = everything();
    assert_eq!(
        rows(&loaded, "agent"),
        [
            row("global/plugins/gp/agents/a.md", Some("gp")),
            row("global/hae.jsonc", None),
            row("global/agents/a.md", None),
            row("repo/.hae/plugins/dp/agents/a.md", Some("dp")),
            row("repo/vendor/lp/agents/a.md", Some("lp")),
            row("repo/hae.jsonc", None),
            row("repo/.claude/agents/a.md", None),
            row("repo/.hae/agents/a.md", None),
            row("cp/agents/a.md", Some("cp")),
            row("EnvContent", None),
        ]
    );
    assert_eq!(loaded.config.agent["a"].prompt.as_deref(), Some("content"));
    let plugins: Vec<_> = loaded.plugins.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(plugins, ["gp", "dp", "lp", "cp"]);
}

#[test]
fn skill_roots_in_one_order() {
    let (_tmp, loaded) = everything();
    assert_eq!(
        rows(&loaded, "skill"),
        [
            row("global/plugins/gp/skills/s/SKILL.md", Some("gp")),
            row("global/skills/s/SKILL.md", None),
            row("repo/.hae/plugins/dp/skills/s/SKILL.md", Some("dp")),
            row("repo/vendor/lp/skills/s/SKILL.md", Some("lp")),
            row("repo/.claude/skills/s/SKILL.md", None),
            row("repo/.hae/skills/s/SKILL.md", None),
            row("cp/skills/s/SKILL.md", Some("cp")),
            row("repo/extra/s/SKILL.md", None),
        ]
    );
    // The project's skills (the `skills.paths` one included) never replace the user's (T27).
    assert_eq!(loaded.skills[0].description, "cp");
}
