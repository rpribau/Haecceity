//! Skill readiness (research `hermes-agent.md` §6 SK2): what a skill declares it needs against
//! this host and the tools of a request. Only names are checked: a command is looked up on
//! `PATH` (never run), an environment variable is tested for presence (its value is never
//! printed, logged or kept).

use std::path::Path;

use serde_json::Value;

use crate::SkillInfo;

/// hermes-agent tool names with our equivalent (also used for the "In this harness" line).
pub const HERMES_TOOLS: &[(&str, &str)] = &[
    ("terminal", "bash"),
    ("read_file", "read"),
    ("write_file", "write"),
    ("patch", "edit"),
    ("search_files", "grep"),
    ("web_extract", "webfetch"),
    ("web_search", "web_search"),
    ("todo_list", "todowrite"),
    ("clarify", "ask_user"),
    ("delegate_task", "task"),
    ("skill_view", "skill"),
    ("skills_list", "skill"),
];

/// hermes-agent toolsets with the tools of ours that stand for them. A toolset not listed
/// (`browser`, `vision`, `kanban`, …) has no equivalent and is named as needed.
const HERMES_TOOLSETS: &[(&str, &[&str])] = &[
    ("terminal", &["bash"]),
    ("file", &["read", "write", "edit"]),
    ("todo", &["todowrite"]),
    ("clarify", &["ask_user"]),
    ("delegation", &["task"]),
    ("skills", &["skill"]),
    ("web", &["web_search", "webfetch"]),
];

/// Tools hae can offer without MCP: the built-ins plus `task`, `ask_user` and `skill`
/// (pinned against the registry by `hae-core/tests/hermes_skills.rs`). Used where no
/// request exists (`hae extensions`, the survey example).
pub const BUILTIN_TOOLS: &[&str] = &[
    "ask_user",
    "bash",
    "edit",
    "glob",
    "grep",
    "list",
    "read",
    "skill",
    "task",
    "todowrite",
    "web_search",
    "webfetch",
    "write",
];

/// What the host lacks for `skill`: a platform (`macos`), a command (`memo`) or an
/// environment variable (`$NAME`). Computed once at discovery.
pub(crate) fn host_needs(skill: &SkillInfo) -> Vec<String> {
    let mut needs = Vec::new();
    let os = std::env::consts::OS;
    if !skill.platforms.is_empty()
        && !skill.platforms.iter().any(|p| {
            let p = p.to_lowercase();
            p == os || (os == "macos" && p == "darwin")
        })
    {
        needs.push(skill.platforms.join(" or "));
    }
    let prerequisites = skill.fields.get("prerequisites");
    for command in names(prerequisites.and_then(|p| p.get("commands"))) {
        if !on_path(&command) {
            needs.push(command);
        }
    }
    let mut vars = names(prerequisites.and_then(|p| p.get("env_vars")));
    if let Some(Value::Array(items)) = skill.fields.get("required_environment_variables") {
        let required = items
            .iter()
            .filter(|i| i.get("optional") != Some(&Value::Bool(true)));
        vars.extend(required.filter_map(|i| i.get("name")?.as_str().map(str::to_owned)));
    }
    for var in vars {
        let set = std::env::var_os(&var).is_some_and(|v| !v.is_empty());
        let named = format!("${var}");
        if !set && !needs.contains(&named) {
            needs.push(named);
        }
    }
    needs
}

/// `Ok` when `skill` may be offered in a request with the tools `offered`; otherwise the status for
/// listings, `needs: memo, web_search` or `fallback: not needed, bash is available`.
pub fn readiness(skill: &SkillInfo, offered: &[&str]) -> Result<(), String> {
    let hermes = skill.fields.get("metadata").and_then(|m| m.get("hermes"));
    let list = |key: &str| names(hermes.and_then(|h| h.get(key)));
    let mut needs = skill.needs.clone();
    for toolset in list("requires_toolsets") {
        if !toolset_available(&toolset, offered) {
            needs.push(toolset);
        }
    }
    for tool in list("requires_tools") {
        if !tool_available(&tool, offered) {
            needs.push(tool);
        }
    }
    if !needs.is_empty() {
        return Err(format!("needs: {}", needs.join(", ")));
    }
    // A fallback skill stands in for tools that are missing; when all of them exist it hides.
    let mut primary: Vec<String> = list("fallback_for_toolsets")
        .into_iter()
        .filter(|t| toolset_available(t, offered))
        .collect();
    primary.extend(
        list("fallback_for_tools")
            .into_iter()
            .filter(|t| tool_available(t, offered)),
    );
    let declared = list("fallback_for_toolsets").len() + list("fallback_for_tools").len();
    if declared > 0 && primary.len() == declared {
        return Err(format!(
            "fallback: not needed, {} available",
            primary.join(", ")
        ));
    }
    Ok(())
}

/// Ours for a hermes tool name, or the name itself (also matched as an MCP tool's last part,
/// `mcp__<server>__<name>`).
fn tool_available(tool: &str, offered: &[&str]) -> bool {
    match HERMES_TOOLS.iter().find(|(theirs, _)| *theirs == tool) {
        Some((_, ours)) if offered.contains(ours) => true,
        // An MCP tool named like the hermes tool also stands for it (`mcp__brave__web_search`).
        _ => offered.iter().any(|t| {
            *t == tool
                || t.strip_prefix("mcp__")
                    .is_some_and(|t| t.ends_with(&format!("__{tool}")))
        }),
    }
}

fn toolset_available(toolset: &str, offered: &[&str]) -> bool {
    HERMES_TOOLSETS
        .iter()
        .find(|(theirs, _)| *theirs == toolset)
        .is_some_and(|(_, ours)| ours.iter().all(|t| offered.contains(t)))
}

/// A string or a list of strings.
fn names(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    }
}

/// An executable file `command` in a `PATH` directory (a name with `/` is never looked up).
fn on_path(command: &str) -> bool {
    if command.contains('/') || command.is_empty() {
        return false;
    }
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|dir| executable(&dir.join(command)))
}

#[cfg(unix)]
fn executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn executable(path: &Path) -> bool {
    path.is_file()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ConfigOrigin;
    use serde_json::json;

    fn skill(platforms: &[&str], fields: Value) -> SkillInfo {
        let mut skill = SkillInfo {
            name: "s".into(),
            description: "d".into(),
            version: None,
            authors: Vec::new(),
            platforms: platforms.iter().map(|p| (*p).to_owned()).collect(),
            tags: Vec::new(),
            fields: fields.as_object().unwrap().clone(),
            dir: "/s".into(),
            file: "/s/SKILL.md".into(),
            origin: ConfigOrigin::Global,
            needs: Vec::new(),
        };
        skill.needs = host_needs(&skill);
        skill
    }

    fn status(skill: &SkillInfo, offered: &[&str]) -> Result<(), String> {
        readiness(skill, offered)
    }

    #[test]
    fn platform_commands_and_variables() {
        let here = std::env::consts::OS;
        let other = if here == "linux" { "windows" } else { "linux" };
        assert!(skill(&[here, other], json!({})).needs.is_empty());
        assert_eq!(skill(&[other], json!({})).needs, [other]);
        // `sh` is on PATH wherever the tests run; a name with `/` is never looked up.
        let s = skill(
            &[],
            json!({
                "prerequisites": {"commands": ["sh", "hae-no-such-command", "/bin/sh"],
                                  "env_vars": ["HAE_TEST_UNSET_A"]},
                "required_environment_variables": [
                    {"name": "HAE_TEST_UNSET_A"},
                    {"name": "HAE_TEST_UNSET_B", "optional": true},
                    {"name": "PATH"},
                ],
            }),
        );
        assert_eq!(
            s.needs,
            ["hae-no-such-command", "/bin/sh", "$HAE_TEST_UNSET_A"]
        );
        assert_eq!(
            status(&s, BUILTIN_TOOLS).unwrap_err(),
            "needs: hae-no-such-command, /bin/sh, $HAE_TEST_UNSET_A"
        );
    }

    #[test]
    fn tools_and_toolsets() {
        let s = skill(
            &[],
            json!({"metadata": {"hermes": {
                "requires_toolsets": ["terminal", "file", "kanban"],
                "requires_tools": ["read_file", "web_search", "browser_exec"],
            }}}),
        );
        // `web_search` is ours since WE9.
        assert_eq!(
            status(&s, BUILTIN_TOOLS).unwrap_err(),
            "needs: kanban, browser_exec"
        );
        // Our tool missing from the request; an MCP tool's last part stands for a hermes tool.
        let s = skill(
            &[],
            json!({"metadata": {"hermes": {"requires_toolsets": ["terminal"], "requires_tools": ["web_search"]}}}),
        );
        assert_eq!(
            status(&s, &["read"]).unwrap_err(),
            "needs: terminal, web_search"
        );
        assert!(status(&s, &["bash", "mcp__brave__web_search"]).is_ok());
        assert!(status(&s, &["bash", "web_search_x"]).is_err());
    }

    #[test]
    fn fallback_hides_when_the_primary_exists() {
        let s = skill(
            &[],
            json!({"metadata": {"hermes": {"fallback_for_toolsets": ["terminal"], "fallback_for_tools": ["web_search"]}}}),
        );
        assert!(status(&s, &["bash"]).is_ok());
        assert_eq!(
            status(&s, &["bash", "mcp__x__web_search"]).unwrap_err(),
            "fallback: not needed, terminal, web_search available"
        );
    }
}
