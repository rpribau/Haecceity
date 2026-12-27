//! Skills (design `V0.1-EXTENSIONS.md` B2): `SKILL.md` folders found under the skill roots.
//! Only the frontmatter is read here; core reads the body when the model loads the skill.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::{ConfigOrigin, ItemSource};

/// Skills offered at most, by name; the rest are left out with one warning. The model sees a
/// budgeted index of them (core `skill.rs`), so the cap is about memory, not tokens.
pub const MAX_SKILLS: usize = 200;
/// Longest description kept, in characters (the Agent Skills limit); the index cuts shorter.
const MAX_DESCRIPTION: usize = 1024;
/// Directories below a root searched for `SKILL.md`.
const MAX_DEPTH: usize = 4;

/// Skill roots of one project directory, lowest precedence first.
pub(crate) const PROJECT_DIRS: &[&str] = &[
    ".claude/skills",
    ".agents/skills",
    ".opencode/skills",
    ".opencode/skill",
    ".hae/skills",
];

/// One discovered skill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillInfo {
    pub name: String,
    /// Cut to 1024 characters.
    pub description: String,
    /// `version` (hermes and skills.sh), as written.
    pub version: Option<String>,
    /// `author` and `authors`, each a string or a list.
    pub authors: Vec<String>,
    /// `platforms` (`macos`, `linux`, `windows`); empty = all. Not applied yet (readiness, SK2).
    pub platforms: Vec<String>,
    /// `tags` and `metadata.hermes.tags`.
    pub tags: Vec<String>,
    /// `prerequisites`, `required_environment_variables`, `required_credential_files`,
    /// `metadata`, `triggers`, `dependencies`, `environments` and `argument-hint` as parsed.
    /// Declarations only: nothing here is run.
    pub fields: Map<String, Value>,
    /// What this host lacks for it (platform, `PATH` command, `$VARIABLE`), found at discovery;
    /// [`crate::readiness`] adds the tools of a request. Not empty: never offered to the model.
    pub needs: Vec<String>,
    /// The directory holding `SKILL.md`.
    pub dir: PathBuf,
    /// `dir/SKILL.md`.
    pub file: PathBuf,
    pub origin: ConfigOrigin,
}

/// A skill installed from a hub (hae's store or Hermes' `.hub/lock.json`): a trust item
/// (TR4), never offered to the model before the trust state approves its current content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledSkill {
    pub skill: SkillInfo,
    /// The trust item's id: the store name for hae's store, `hermes/<install_path>` for a
    /// Hermes hub skill.
    pub id: String,
    /// Where it came from, as the lock records it (untrusted text: shown, hashed, never obeyed).
    pub source: String,
    pub trust_level: String,
    pub license: Option<String>,
    /// The canonical folder: what the content hash covers.
    pub dir: PathBuf,
}

impl SkillInfo {
    /// `argument-hint` (Claude Code, skills.sh): shown after `/name` in the popup (SK4).
    pub fn argument_hint(&self) -> Option<&str> {
        self.fields.get("argument-hint").and_then(Value::as_str)
    }

    /// `user-invocable: false` keeps it out of the user's `/name` (the model may still load it).
    pub fn user_invocable(&self) -> bool {
        self.fields.get("user-invocable") != Some(&Value::Bool(false))
    }

    /// `disable-model-invocation: true` keeps it out of the `skill` tool (only `/name` loads it).
    pub fn model_invocable(&self) -> bool {
        self.fields.get("disable-model-invocation") != Some(&Value::Bool(true))
    }
}

/// The status of an installed skill's `hae extensions` row.
pub const INSTALLED_STATUS: &str = "installed: approve it with /trust";

/// The skills under `roots` (lowest precedence first): the winners sorted by name (at most
/// [`MAX_SKILLS`]), one `hae extensions` row per skill found, and the warnings. A later root
/// wins a name clash. `shown` spells paths in warnings and rows. Installed (hub) skills are never
/// among them.
pub fn discover_skills(
    roots: &[(PathBuf, ConfigOrigin)],
    shown: &dyn Fn(&Path) -> String,
) -> (Vec<SkillInfo>, Vec<ItemSource>, Vec<String>) {
    let (skills, _, sources, warnings) = discover_within(roots, None, shown);
    (skills, sources, warnings)
}

/// [`discover_skills`]; with `project_root`, a project skill whose `SKILL.md` resolves outside
/// it (the file, its directory or a root symlinked out) is skipped with a warning (T25-001).
pub(crate) fn discover_within(
    roots: &[(PathBuf, ConfigOrigin)],
    project_root: Option<&Path>,
    shown: &dyn Fn(&Path) -> String,
) -> (
    Vec<SkillInfo>,
    Vec<InstalledSkill>,
    Vec<ItemSource>,
    Vec<String>,
) {
    let mut skills: Vec<SkillInfo> = Vec::new();
    let mut installed_skills: Vec<InstalledSkill> = Vec::new();
    let mut sources: Vec<ItemSource> = Vec::new();
    let mut warnings = Vec::new();
    // Installed skills are trust items: never offered as ordinary skills (SK5, TR4). The check
    // is on real paths, whatever root or link reached them (T43-005).
    let hub = crate::data_dir().and_then(|d| d.join("skills-hub").canonicalize().ok());
    for (root, origin) in roots {
        let mut dirs = Vec::new();
        skill_dirs(root, 0, &mut dirs);
        for dir in dirs {
            if let Some(held) = installed(&dir, hub.as_deref()) {
                let file = dir.join("SKILL.md");
                let name = dir
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let mut status = INSTALLED_STATUS.to_owned();
                match held {
                    // Listed once, from the store's own lock (`store_skills`).
                    Held::Store => warnings.push(format!(
                        "{}: in hae's skill store; it is offered from there once approved \
                         (/trust), not through this path",
                        shown(&file)
                    )),
                    Held::Unreadable(lock) => {
                        status = "in a Hermes folder whose lock cannot be read".to_owned();
                        warnings.push(format!(
                            "{}: {} cannot be read; the skill is not loaded",
                            shown(&file),
                            shown(&lock)
                        ));
                    }
                    Held::Hermes {
                        id,
                        source,
                        trust_level,
                        real,
                    } => {
                        warnings.push(format!(
                            "{}: installed by Hermes from {} ({}); not loaded until it is \
                             approved (/trust)",
                            shown(&file),
                            source,
                            trust_level
                        ));
                        if !installed_skills.iter().any(|i| i.dir == real) {
                            let found =
                                read_skill(&real, ConfigOrigin::Global, shown, &mut warnings);
                            if let Some(skill) = found {
                                installed_skills.push(InstalledSkill {
                                    skill,
                                    id,
                                    source,
                                    trust_level,
                                    license: None,
                                    dir: real,
                                });
                            }
                        }
                    }
                }
                sources.push(ItemSource {
                    kind: "skill",
                    name,
                    path: Some(file),
                    origin: *origin,
                    status,
                    plugin: None,
                });
                continue;
            }
            if let Some(project_root) = project_root
                && *origin == ConfigOrigin::Project
                && crate::escapes_root(project_root, &dir.join("SKILL.md"))
            {
                warnings.push(format!(
                    "{}: resolves outside the project; file ignored",
                    shown(&dir.join("SKILL.md"))
                ));
                continue;
            }
            let Some(skill) = read_skill(&dir, *origin, shown, &mut warnings) else {
                continue;
            };
            let here = shown(&skill.file);
            // A project skill never replaces one of the user's (T27).
            if let Some(theirs) = skills
                .iter()
                .find(|s| s.name == skill.name && s.origin != ConfigOrigin::Project)
                .filter(|_| *origin == ConfigOrigin::Project)
            {
                warnings.push(format!(
                    "{here}: skill '{}' is shadowed by {} (yours); the project skill is ignored",
                    skill.name,
                    shown(&theirs.file)
                ));
                sources.push(ItemSource {
                    kind: "skill",
                    name: skill.name.clone(),
                    path: Some(skill.file.clone()),
                    origin: *origin,
                    status: format!("ignored (yours: {})", shown(&theirs.file)),
                    plugin: None,
                });
                continue;
            }
            if let Some(i) = skills.iter().position(|s| s.name == skill.name) {
                let earlier = skills.remove(i);
                warnings.push(format!(
                    "{}: skill '{}' is shadowed by {here}",
                    shown(&earlier.file),
                    skill.name
                ));
            }
            for earlier in sources.iter_mut().filter(|s| s.name == skill.name) {
                if !earlier.status.starts_with("shadowed") && !earlier.status.starts_with("ignored")
                {
                    earlier.status = format!("shadowed by {here}");
                }
            }
            sources.push(ItemSource {
                kind: "skill",
                name: skill.name.clone(),
                path: Some(skill.file.clone()),
                origin: *origin,
                status: "ok".to_owned(),
                plugin: None,
            });
            skills.push(skill);
        }
    }
    skills.sort_by(|a, b| a.name.cmp(&b.name));
    if skills.len() > MAX_SKILLS {
        let left_out = skills.split_off(MAX_SKILLS);
        let names: Vec<&str> = left_out.iter().map(|s| s.name.as_str()).collect();
        warnings.push(format!(
            "{} skills found; only the first {MAX_SKILLS} by name are offered, left out: {}",
            MAX_SKILLS + left_out.len(),
            names.join(", ")
        ));
        for source in &mut sources {
            if source.status == "ok" && names.contains(&source.name.as_str()) {
                source.status = format!("left out (more than {MAX_SKILLS} skills)");
            }
        }
    }
    (skills, installed_skills, sources, warnings)
}
/// Why a skill folder is held back from the ordinary skills.
enum Held {
    /// Its folder or its `SKILL.md` is in hae's store.
    Store,
    /// A Hermes `.hub/lock.json` above its real folder records it.
    Hermes {
        id: String,
        source: String,
        trust_level: String,
        real: PathBuf,
    },
    /// A Hermes lock above it cannot be read: fail closed.
    Unreadable(PathBuf),
}

/// Whether the skill at `dir` is installed from a hub, decided on real paths (T43-005): its
/// folder or `SKILL.md` resolves into hae's store, or a Hermes `.hub/lock.json` in any
/// folder above its real folder (or above its real `SKILL.md`) records it. Every lock entry
/// counts, `builtin` included: a lock file is data a hub wrote, and a `trust_level` in it proves
/// nothing.
fn installed(dir: &Path, hub: Option<&Path>) -> Option<Held> {
    let real_dir = dir.canonicalize().ok();
    let real_file = dir.join("SKILL.md").canonicalize().ok();
    if let Some(hub) = hub
        && [&real_dir, &real_file]
            .iter()
            .any(|p| p.as_ref().is_some_and(|p| p.starts_with(hub)))
    {
        return Some(Held::Store);
    }
    let file_dir = real_file
        .as_ref()
        .and_then(|f| f.parent().map(Path::to_path_buf));
    for real in [real_dir, file_dir].into_iter().flatten() {
        for folder in real.ancestors().skip(1) {
            let lock = folder.join(".hub/lock.json");
            if !lock.exists() {
                continue;
            }
            let Some(entries) = std::fs::read_to_string(&lock)
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                .and_then(|v| v.get("installed")?.as_object().cloned())
            else {
                return Some(Held::Unreadable(lock));
            };
            let rel = real
                .strip_prefix(folder)
                .ok()?
                .to_string_lossy()
                .replace('\\', "/");
            let text =
                |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or("").to_owned();
            if let Some((name, entry)) = entries.iter().find(|(name, e)| {
                let path = text(e, "install_path");
                if path.is_empty() {
                    **name == rel
                } else {
                    path == rel
                }
            }) {
                let _ = name;
                return Some(Held::Hermes {
                    id: format!("hermes/{rel}"),
                    source: text(entry, "source"),
                    trust_level: text(entry, "trust_level"),
                    real,
                });
            }
        }
    }
    None
}

/// The skills hae's store records in its `lock.json` (`<data_dir>/skills-hub`, SK5), each
/// read from its own folder in the store (a real folder directly in it, as
/// `hae_skills::Store::installed_dir` requires). Lock text is untrusted data.
pub(crate) fn store_skills(
    hub: &Path,
    shown: &dyn Fn(&Path) -> String,
    warnings: &mut Vec<String>,
) -> Vec<InstalledSkill> {
    let lock = hub.join("lock.json");
    let Ok(text) = std::fs::read_to_string(&lock) else {
        return Vec::new();
    };
    let Some(entries) = serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|v| v.get("installed")?.as_object().cloned())
    else {
        warnings.push(format!(
            "{}: not a valid skill lock; no installed skill is offered",
            shown(&lock)
        ));
        return Vec::new();
    };
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).map(str::to_owned);
    let mut out = Vec::new();
    for (name, entry) in entries {
        let rel = text(&entry, "install_path").unwrap_or_default();
        let simple = Path::new(&rel).components().count() == 1
            && matches!(
                Path::new(&rel).components().next(),
                Some(std::path::Component::Normal(_))
            );
        let dir = hub.join(&rel);
        let real_dir = std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir());
        let Some(real) = dir.canonicalize().ok().filter(|_| simple && real_dir) else {
            warnings.push(format!(
                "{}: installed skill {name} is not a folder in the store; not offered",
                shown(&dir)
            ));
            continue;
        };
        // Its SKILL.md must be in the store too (not a link out of it).
        if !dir
            .join("SKILL.md")
            .canonicalize()
            .is_ok_and(|f| f.starts_with(hub))
        {
            continue;
        }
        if let Some(skill) = read_skill(&real, ConfigOrigin::Global, shown, warnings) {
            out.push(InstalledSkill {
                skill,
                id: name.clone(),
                source: text(&entry, "resolved").unwrap_or_default(),
                trust_level: text(&entry, "trust_level").unwrap_or_default(),
                license: text(&entry, "license"),
                dir: real,
            });
        }
    }
    out
}

/// The real frontmatter rules on one folder holding `SKILL.md`, without the discovery walk
/// and its store guard (the skill store checks its quarantine with it): the skill, or `None`
/// with the reason in the warnings.
pub fn read_skill_dir(dir: &Path) -> (Option<SkillInfo>, Vec<String>) {
    let mut warnings = Vec::new();
    let shown = |p: &Path| p.display().to_string();
    let skill = read_skill(dir, ConfigOrigin::Global, &shown, &mut warnings);
    (skill, warnings)
}

/// Directories under `dir` holding a `SKILL.md`, sorted; a skill directory is not searched
/// further, hidden directories and `node_modules` are skipped.
fn skill_dirs(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if dir.join("SKILL.md").is_file() {
        out.push(dir.to_path_buf());
        return;
    }
    if depth == MAX_DEPTH {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut children: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            !name.starts_with('.') && name != "node_modules" && p.is_dir()
        })
        .collect();
    children.sort();
    for child in children {
        skill_dirs(&child, depth + 1, out);
    }
}

/// The Agent Skills rule `^[a-z0-9]+(-[a-z0-9]+)*$`, 1–64 characters.
pub(crate) fn valid_name(name: &str) -> bool {
    name.len() <= 64
        && !name.is_empty()
        && name.split('-').all(|part| {
            !part.is_empty() && part.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9'))
        })
}

/// The frontmatter of `dir/SKILL.md` (B2 "Fields"); `None` = skipped with a warning.
fn read_skill(
    dir: &Path,
    origin: ConfigOrigin,
    shown: &dyn Fn(&Path) -> String,
    warnings: &mut Vec<String>,
) -> Option<SkillInfo> {
    let file = dir.join("SKILL.md");
    let here = shown(&file);
    // fix-T91r: the one door (never a no-read place; the body is read again by the skill tool,
    // judged inside the project there).
    let parsed = crate::opened::read_judged(&file)
        .map(|(_, bytes)| String::from_utf8_lossy(&bytes).into_owned())
        .map_err(|e| e.to_string())
        .and_then(|text| {
            crate::frontmatter::parse(&text)
                .map(|(front, _)| front)
                .map_err(|e| e.to_string())
        });
    let front = match parsed {
        Ok(front) => front,
        Err(message) => {
            warnings.push(format!("{here}: {message}; file ignored"));
            return None;
        }
    };
    let dir_name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut name = None;
    let mut description = None;
    let mut version = None;
    let (mut authors, mut platforms, mut tags) = (Vec::new(), Vec::new(), Vec::new());
    let mut fields = Map::new();
    for (key, value) in front {
        // hermes-agent and skills.sh fields (hermes-agent.md §2.2): kept, no warning.
        let list = match key.as_str() {
            "author" | "authors" => Some(&mut authors),
            "platforms" => Some(&mut platforms),
            "tags" => Some(&mut tags),
            _ => None,
        };
        if let Some(list) = list {
            match strings(&value) {
                Some(values) => list.extend(values),
                None => warnings.push(format!(
                    "{here}: field `{key}` is not a string or a list of strings; ignored"
                )),
            }
            continue;
        }
        match key.as_str() {
            "name" => name = Some(value),
            "description" => description = value.as_str().map(|d| d.trim().to_owned()),
            "version" => match value {
                Value::String(_) | Value::Number(_) => {
                    version = Some(value.as_str().map_or(value.to_string(), str::to_owned))
                }
                _ => warnings.push(format!("{here}: field `version` is not a string; ignored")),
            },
            "metadata" => {
                if let Some(hermes_tags) = value.pointer("/hermes/tags").and_then(strings) {
                    tags.extend(hermes_tags);
                }
                fields.insert(key, value);
            }
            "prerequisites"
            | "required_environment_variables"
            | "required_credential_files"
            | "triggers"
            | "dependencies"
            | "environments"
            | "argument-hint" => {
                fields.insert(key, value);
            }
            "user-invocable" | "disable-model-invocation" => match value {
                Value::Bool(_) => {
                    fields.insert(key, value);
                }
                _ => warnings.push(format!(
                    "{here}: field `{key}` is not true or false; ignored"
                )),
            },
            "license" | "compatibility" => {}
            "allowed-tools" | "disallowed-tools" => warnings.push(format!(
                "{here}: field `{key}`: skills cannot change tool permissions in hae; ignored"
            )),
            _ => warnings.push(format!("{here}: field `{key}` is not supported; ignored")),
        }
    }
    let name = match name {
        None => dir_name.clone(),
        Some(Value::String(name)) => name,
        Some(other) => {
            warnings.push(format!(
                "{here}: name {other} is not a string; file ignored"
            ));
            return None;
        }
    };
    if !valid_name(&name) {
        warnings.push(format!(
            "{here}: name `{name}` is not valid (lowercase letters, digits and single hyphens; \
             max 64); file ignored"
        ));
        return None;
    }
    if name != dir_name {
        warnings.push(format!(
            "{here}: name `{name}` differs from the directory name `{dir_name}`; using `{name}`"
        ));
    }
    let Some(mut description) = description.filter(|d| !d.is_empty()) else {
        warnings.push(format!(
            "{here}: field `description` is required; file ignored"
        ));
        return None;
    };
    if description.chars().count() > MAX_DESCRIPTION {
        description = description.chars().take(MAX_DESCRIPTION).collect();
        warnings.push(format!(
            "{here}: description is longer than {MAX_DESCRIPTION} characters; cut in the listing"
        ));
    }
    let mut skill = SkillInfo {
        name,
        description,
        version,
        authors,
        platforms,
        tags,
        fields,
        dir: dir.to_path_buf(),
        file,
        origin,
        needs: Vec::new(),
    };
    skill.needs = crate::readiness::host_needs(&skill);
    Some(skill)
}

/// A string or a list of scalars, as strings; `None` for anything else.
fn strings(value: &Value) -> Option<Vec<String>> {
    let one = |v: &Value| match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(_) | Value::Bool(_) => Some(v.to_string()),
        _ => None,
    };
    match value {
        Value::Array(items) => items.iter().map(one).collect(),
        other => one(other).map(|s| vec![s]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn skill(dir: &Path, front: &str) {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join("SKILL.md"), format!("---\n{front}\n---\nBody.\n")).unwrap();
    }

    fn discover(roots: &[&Path]) -> (Vec<SkillInfo>, Vec<ItemSource>, Vec<String>) {
        let roots: Vec<_> = roots
            .iter()
            .map(|r| (r.to_path_buf(), ConfigOrigin::Project))
            .collect();
        let base = roots[0].0.parent().unwrap().to_path_buf();
        discover_skills(&roots, &|p| {
            p.strip_prefix(&base).unwrap_or(p).display().to_string()
        })
    }

    fn names(skills: &[SkillInfo]) -> Vec<&str> {
        skills.iter().map(|s| s.name.as_str()).collect()
    }

    #[test]
    fn depth_stop_and_skipped_directories() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("skills");
        skill(&root.join("top"), "description: d");
        skill(&root.join("a/b/c/deep"), "description: d");
        skill(&root.join("a/b/c/d/too-deep"), "description: d");
        // A skill directory is not searched further.
        skill(&root.join("top/nested"), "description: d");
        skill(&root.join(".hidden/x"), "description: d");
        skill(&root.join("node_modules/y"), "description: d");
        let (skills, _, warnings) = discover(&[&root]);
        assert_eq!(names(&skills), ["deep", "top"]);
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn later_root_wins_and_warns() {
        let tmp = tempfile::tempdir().unwrap();
        let (low, high) = (tmp.path().join("low"), tmp.path().join("high"));
        skill(&low.join("db"), "description: low");
        skill(&low.join("other"), "description: o");
        skill(&high.join("db"), "description: high");
        let (skills, sources, warnings) = discover(&[&low, &high]);
        assert_eq!(names(&skills), ["db", "other"]);
        assert_eq!(skills[0].description, "high");
        assert_eq!(
            warnings,
            ["low/db/SKILL.md: skill 'db' is shadowed by high/db/SKILL.md"]
        );
        let statuses: Vec<_> = sources
            .iter()
            .map(|s| (s.name.as_str(), s.status.as_str()))
            .collect();
        assert_eq!(
            statuses,
            [
                ("db", "shadowed by high/db/SKILL.md"),
                ("other", "ok"),
                ("db", "ok")
            ]
        );
    }

    #[test]
    fn name_and_description_rules() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("skills");
        skill(
            &root.join("plain"),
            "description: d\nlicense: MIT\nmetadata:\n  a: b",
        );
        skill(&root.join("renamed"), "name: other-name\ndescription: d");
        skill(&root.join("bad"), "name: Bad_Name\ndescription: d");
        skill(&root.join("double--dash"), "description: d");
        skill(&root.join("nodesc"), "name: nodesc");
        skill(&root.join("empty"), "description: \"  \"");
        skill(
            &root.join("tools"),
            "description: d\nallowed-tools: [Bash]\ncolor: red",
        );
        fs::create_dir_all(root.join("broken")).unwrap();
        fs::write(root.join("broken/SKILL.md"), "---\na: &x 1\n---\n").unwrap();
        let (skills, _, warnings) = discover(&[&root]);
        assert_eq!(names(&skills), ["other-name", "plain", "tools"]);
        let expected = [
            "skills/bad/SKILL.md: name `Bad_Name` is not valid",
            "skills/broken/SKILL.md: frontmatter line 2",
            "skills/double--dash/SKILL.md: name `double--dash` is not valid",
            "skills/empty/SKILL.md: field `description` is required; file ignored",
            "skills/nodesc/SKILL.md: field `description` is required; file ignored",
            "skills/renamed/SKILL.md: name `other-name` differs from the directory name `renamed`",
            "skills/tools/SKILL.md: field `allowed-tools`: skills cannot change tool permissions",
            "skills/tools/SKILL.md: field `color` is not supported; ignored",
        ];
        assert_eq!(warnings.len(), expected.len(), "{warnings:#?}");
        for (warning, start) in warnings.iter().zip(expected) {
            assert!(warning.starts_with(start), "{warning} !~ {start}");
        }
        assert!(valid_name("a-1") && valid_name(&"a".repeat(64)));
        assert!(!valid_name("-a") && !valid_name("a-") && !valid_name(&"a".repeat(65)));
    }

    #[test]
    fn hermes_fields_without_warnings() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("skills");
        skill(
            &root.join("h"),
            "description: d\nversion: 2\nauthor: A, B\nauthors: [C]\nplatforms: [linux]\n\
             tags: [x]\nmetadata:\n  hermes:\n    tags: [y]\nprerequisites:\n  commands: [jq]\n\
             required_environment_variables:\n  - name: K\nrequired_credential_files:\n  - path: t\n\
             triggers: [x]\ndependencies: [y]\nenvironments: [z]\nargument-hint: \"[a]\"",
        );
        skill(
            &root.join("odd"),
            "description: d\nplatforms:\n  a: b\nversion: [1]",
        );
        let (skills, _, warnings) = discover(&[&root]);
        let h = &skills[0];
        assert_eq!(h.version.as_deref(), Some("2"));
        assert_eq!(h.authors, ["A, B", "C"]);
        assert_eq!(
            (h.platforms.as_slice(), h.tags.as_slice()),
            (
                &["linux".to_owned()][..],
                &["x".to_owned(), "y".to_owned()][..]
            )
        );
        let keys: Vec<&str> = h.fields.keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            [
                "metadata",
                "prerequisites",
                "required_environment_variables",
                "required_credential_files",
                "triggers",
                "dependencies",
                "environments",
                "argument-hint"
            ]
        );
        assert_eq!(
            warnings,
            [
                "skills/odd/SKILL.md: field `platforms` is not a string or a list of strings; ignored",
                "skills/odd/SKILL.md: field `version` is not a string; ignored",
            ]
        );
    }

    #[test]
    fn hermes_installed_skills_are_not_loaded() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("skills");
        skill(&root.join("cat/comm"), "description: d");
        skill(&root.join("cat/base"), "description: d");
        skill(&root.join("mine"), "description: d");
        fs::create_dir_all(root.join(".hub")).unwrap();
        fs::write(
            root.join(".hub/lock.json"),
            r#"{"version": 1, "installed": {
                "comm": {"trust_level": "community", "install_path": "cat/comm", "source": "skills.sh"},
                "base": {"trust_level": "builtin", "install_path": "cat/base", "source": "official"}}}"#,
        )
        .unwrap();
        let (skills, sources, warnings) = discover(&[&root]);
        // T43-005: a `builtin` claim in a lock proves nothing; both are held back.
        assert_eq!(names(&skills), ["mine"]);
        assert_eq!(
            warnings,
            [
                "skills/cat/base/SKILL.md: installed by Hermes from official (builtin); not loaded until it is approved (/trust)",
                "skills/cat/comm/SKILL.md: installed by Hermes from skills.sh (community); not loaded until it is approved (/trust)",
            ]
        );
        let comm = sources.iter().find(|s| s.name == "comm").unwrap();
        assert_eq!(comm.status, "installed: approve it with /trust");
        // An unreadable lock: fail closed for the whole folder.
        fs::write(root.join(".hub/lock.json"), "{").unwrap();
        let (skills, _, warnings) = discover(&[&root]);
        assert!(skills.is_empty());
        assert_eq!(warnings.len(), 3, "{warnings:?}");
    }

    #[test]
    fn store_skills_are_not_loaded() {
        let tmp = tempfile::tempdir().unwrap();
        let hub = tmp.path().join("skills-hub");
        skill(&hub.join("quotes"), "description: d");
        let hub = hub.canonicalize().unwrap();
        assert!(matches!(
            installed(&hub.join("quotes"), Some(&hub)),
            Some(Held::Store)
        ));
        let other = tmp.path().join("other");
        skill(&other, "description: d");
        assert!(installed(&other, Some(&hub)).is_none());
        // T43-005: a folder whose SKILL.md is a link into the store is held back too.
        let linked = tmp.path().join("linked");
        fs::create_dir_all(&linked).unwrap();
        std::os::unix::fs::symlink(hub.join("quotes/SKILL.md"), linked.join("SKILL.md")).unwrap();
        assert!(matches!(installed(&linked, Some(&hub)), Some(Held::Store)));
    }

    #[test]
    fn long_description_is_cut() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("skills");
        skill(
            &root.join("long"),
            &format!("description: {}", "é".repeat(1100)),
        );
        let (skills, _, warnings) = discover(&[&root]);
        assert_eq!(skills[0].description, "é".repeat(1024));
        assert_eq!(
            warnings,
            [
                "skills/long/SKILL.md: description is longer than 1024 characters; cut in the listing"
            ]
        );
    }

    #[test]
    fn at_most_two_hundred_by_name() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("skills");
        for i in 0..202 {
            skill(&root.join(format!("s{i:03}")), "description: d");
        }
        let (skills, sources, warnings) = discover(&[&root]);
        assert_eq!(skills.len(), MAX_SKILLS);
        assert_eq!(skills.last().unwrap().name, "s199");
        assert_eq!(
            warnings,
            ["202 skills found; only the first 200 by name are offered, left out: s200, s201"]
        );
        assert_eq!(sources[201].status, "left out (more than 200 skills)");
    }
}
