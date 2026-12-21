//! Skill roots as `load` builds them (design `V0.1-EXTENSIONS.md` B2): the built-in roots in
//! order, `skills.paths` resolution and the project-outside-root refusal, `extensions.project`.

use std::fs;
use std::path::PathBuf;

use hae_config::{ConfigOrigin, LoadOptions, load};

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

    fn skill(&self, dir: &str, description: &str) {
        self.write(
            &format!("{dir}/SKILL.md"),
            &format!("---\ndescription: {description}\n---\nbody\n"),
        );
    }
}

/// `(name, description, origin)` of each skill offered.
fn skills(options: &LoadOptions) -> (Vec<(String, String, ConfigOrigin)>, Vec<String>) {
    let loaded = load(options).unwrap();
    let skills = loaded
        .skills
        .iter()
        .map(|s| (s.name.clone(), s.description.clone(), s.origin))
        .collect();
    (skills, loaded.warnings)
}

#[test]
fn builtin_roots_in_precedence_order() {
    let fx = Fixture::new();
    // global < .claude < .agents < .opencode < .hae; each name defined twice; a project
    // skill never replaces a global one (T27).
    fx.skill("global/skills/a", "global");
    fx.skill("repo/.claude/skills/a", "claude");
    fx.skill("repo/.claude/skills/b", "claude");
    fx.skill("repo/.agents/skills/b", "agents");
    fx.skill("repo/.agents/skills/c", "agents");
    fx.skill("repo/.opencode/skills/c", "opencode");
    fx.skill("repo/.opencode/skill/d", "opencode");
    fx.skill("repo/.hae/skills/d", "hae");
    let (got, warnings) = skills(&fx.options);
    let want = [
        ("a", "global", ConfigOrigin::Global),
        ("b", "agents", ConfigOrigin::Project),
        ("c", "opencode", ConfigOrigin::Project),
        ("d", "hae", ConfigOrigin::Project),
    ]
    .map(|(n, d, o)| (n.to_owned(), d.to_owned(), o));
    assert_eq!(got, want);
    assert_eq!(warnings.len(), 4, "{warnings:#?}");
    assert!(
        warnings[0].starts_with(".claude/skills/a/SKILL.md: skill 'a' is shadowed by")
            && warnings[0].ends_with("(yours); the project skill is ignored"),
        "{warnings:#?}"
    );
    let loaded = load(&fx.options).unwrap();
    let rows: Vec<_> = loaded
        .sources
        .iter()
        .filter(|s| s.kind == "skill")
        .collect();
    assert_eq!(rows.len(), 8);
    assert_eq!(rows.last().unwrap().status, "ok");
}

#[test]
fn skills_paths_resolve_against_the_defining_file() {
    let mut fx = Fixture::new();
    fx.skill("global/extra/g", "via global path");
    fx.skill("repo/tools/skills/p", "via project path");
    fx.skill("outside/o", "outside");
    fx.skill("home-like/h", "absolute");
    fx.write("global/hae.jsonc", r#"{"skills": {"paths": ["extra"]}}"#);
    let (got, _) = skills(&fx.options);
    assert_eq!(got[0].0, "g");
    assert_eq!(got[0].2, ConfigOrigin::Global);

    // A project layer adds to the user's list (T27); its entries outside the root warn.
    let abs = fx.tmp.path().join("home-like").display().to_string();
    fx.write(
        "repo/hae.jsonc",
        &format!(r#"{{"skills": {{"paths": ["tools/skills", "../outside", "{abs}"]}}}}"#),
    );
    let (got, warnings) = skills(&fx.options);
    let names: Vec<_> = got.iter().map(|s| s.0.as_str()).collect();
    assert_eq!(names, ["g", "p"]);
    let outside: Vec<_> = warnings
        .iter()
        .filter(|w| w.contains("is outside the project; ignored"))
        .collect();
    assert_eq!(outside.len(), 2, "{warnings:#?}");
    assert!(outside[0].starts_with("hae.jsonc: skills.paths entry \"../outside\""));

    // HAE_CONFIG_CONTENT entries resolve against cwd and may leave the project.
    fx.options.env.insert(
        "HAE_CONFIG_CONTENT".into(),
        format!(r#"{{"skills": {{"paths": ["{abs}", "tools/skills"]}}}}"#),
    );
    let (got, _) = skills(&fx.options);
    let names: Vec<_> = got.iter().map(|s| s.0.as_str()).collect();
    assert_eq!(names, ["h", "p"]);
}

#[test]
fn extensions_project_false_skips_project_skills() {
    let mut fx = Fixture::new();
    fx.skill("global/skills/g", "global");
    fx.skill("repo/.hae/skills/p", "project");
    fx.skill("repo/more/q", "project path");
    fx.write("repo/hae.jsonc", r#"{"skills": {"paths": ["more"]}}"#);
    fx.options.env.insert(
        "HAE_CONFIG_CONTENT".into(),
        r#"{"extensions": {"project": false}}"#.into(),
    );
    let (got, warnings) = skills(&fx.options);
    let names: Vec<_> = got.iter().map(|s| s.0.as_str()).collect();
    assert_eq!(names, ["g"]);
    assert!(
        warnings.iter().any(|w| w.ends_with(
            "skills.paths from a project config is ignored (extensions.project is false)"
        )),
        "{warnings:#?}"
    );
}
