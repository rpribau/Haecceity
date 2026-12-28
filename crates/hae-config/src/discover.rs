//! Markdown agents and commands (design `V0.1-EXTENSIONS.md` B0, B1): where the files are, and
//! how one file becomes a config layer `{"agent": {name: {...}}}` or `{"command": {name: {...}}}`.
//! Each field is honoured, aliased or ignored with a warning; a field that could restrict the
//! agent and cannot be honoured skips the file (fail closed).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

/// Names of `hae_core::builtin_agents` (hae-config cannot depend on hae-core; a core test
/// pins the two lists together).
pub const BUILTIN_AGENTS: &[&str] = &["build", "learn", "hae-init", "hae-review", "explore"];

/// Commands the TUI handles itself, so a custom command of that name never runs there
/// (`model` and `agent` only with an argument). `/learn` is not one: core runs a custom `learn`
/// command before its built-in one. A project layer cannot define any of these or `learn`
/// (`load.rs`, T30-007).
pub(crate) const TUI_COMMANDS: &[&str] = &[
    "compact", "thinking", "exit", "quit", "model", "models", "agent",
];

/// Tool permission keys a `tools` allowlist covers; MCP tools are not affected.
const TOOL_KEYS: &[&str] = &[
    "read",
    "edit",
    "bash",
    "glob",
    "grep",
    "list",
    "todowrite",
    "webfetch",
    "web_search",
    "task",
    "skill",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    Agent,
    Command,
}

impl Kind {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Kind::Agent => "agent",
            Kind::Command => "command",
        }
    }
}

/// One markdown file to read; `primary` = under OpenCode's `mode(s)/`, a primary agent unless
/// its frontmatter says otherwise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MarkdownFile {
    pub kind: Kind,
    pub path: PathBuf,
    pub primary: bool,
    /// `commands/<ns>/x.md` is the command `ns:x` (SK4, as Claude Code).
    pub namespace: Option<String>,
}

/// The markdown files of one root, lowest precedence first: for the global dir its
/// `agents/`, `agent/`, `commands/`, `command/`; for a project dir its `.claude`, then
/// `.opencode`, then `.hae` directories, each set sorted by path. A commands directory's
/// subdirectory `<ns>` gives the commands `ns:<name>` (one level); any other subdirectory is
/// skipped with one warning.
pub(crate) fn markdown_files(
    root: &Path,
    global: bool,
    shown: &dyn Fn(&Path) -> String,
    warnings: &mut Vec<String>,
) -> Vec<MarkdownFile> {
    use Kind::{Agent, Command};
    let sets: Vec<Vec<(&str, Kind, bool)>> = if global {
        vec![vec![
            ("agents", Agent, false),
            ("agent", Agent, false),
            ("commands", Command, false),
            ("command", Command, false),
        ]]
    } else {
        vec![
            vec![
                (".claude/agents", Agent, false),
                (".claude/commands", Command, false),
            ],
            vec![
                (".opencode/agent", Agent, false),
                (".opencode/agents", Agent, false),
                (".opencode/mode", Agent, true),
                (".opencode/modes", Agent, true),
                (".opencode/command", Command, false),
                (".opencode/commands", Command, false),
            ],
            vec![
                (".hae/agents", Agent, false),
                (".hae/commands", Command, false),
            ],
        ]
    };
    let mut files = Vec::new();
    for set in sets {
        let mut found = Vec::new();
        for (dir, kind, primary) in set {
            let Ok(entries) = std::fs::read_dir(crate::legacy::project_path(root, dir)) else {
                continue;
            };
            for path in entries.flatten().map(|e| e.path()) {
                let namespace = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .filter(|n| kind == Command && path.is_dir() && valid_name(n));
                if let Some(namespace) = namespace {
                    let Ok(inner) = std::fs::read_dir(&path) else {
                        continue;
                    };
                    for file in inner.flatten().map(|e| e.path()) {
                        if file.is_dir() {
                            warnings.push(format!(
                                "{}: commands are read one subdirectory deep; ignored",
                                shown(&file)
                            ));
                        } else if file.extension().is_some_and(|e| e == "md") {
                            found.push(MarkdownFile {
                                kind,
                                path: file,
                                primary,
                                namespace: Some(namespace.clone()),
                            });
                        }
                    }
                } else if path.is_dir() {
                    warnings.push(format!(
                        "{}: subdirectories of an agents or commands directory are not read; \
                         ignored",
                        shown(&path)
                    ));
                } else if path.extension().is_some_and(|e| e == "md") {
                    found.push(MarkdownFile {
                        kind,
                        path,
                        primary,
                        namespace: None,
                    });
                }
            }
        }
        found.sort_by(|a, b| a.path.cmp(&b.path));
        files.extend(found);
    }
    files
}

/// `^[A-Za-z0-9][A-Za-z0-9_.-]{0,63}$`: no `/`, `:` or whitespace, so `/name args` parses.
pub(crate) fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    name.len() <= 64
        && chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

/// A parsed markdown file: its name and the config layer it becomes.
#[derive(Debug)]
pub(crate) struct MarkdownLayer {
    pub name: String,
    pub value: Value,
}

/// Read `file` into a layer. `Err` is the whole warning (`<shown>: …; file ignored`); field
/// warnings are pushed to `warnings`. T90-002: opened once and read through what was opened; a
/// project's file (`project_root`) whose opened object is outside the project is not read.
pub(crate) fn markdown_layer(
    file: &MarkdownFile,
    project_root: Option<&Path>,
    shown: &str,
    warnings: &mut Vec<String>,
) -> Result<MarkdownLayer, String> {
    let skip = |message: String| format!("{shown}: {message}; file ignored");
    let read = match project_root {
        Some(root) => crate::opened::read_text_in(root, &file.path).map(|(_, text)| text),
        // fix-T91r: the person's own (links followed), never a no-read place.
        None => crate::opened::read_judged(&file.path)
            .map(|(_, bytes)| String::from_utf8_lossy(&bytes).into_owned()),
    };
    let text = read.map_err(|e| skip(e.to_string()))?;
    let (front, body) = crate::frontmatter::parse(&text).map_err(|e| skip(e.to_string()))?;
    let name = match front.get("name") {
        Some(Value::String(name)) => name.clone(),
        Some(other) => return Err(skip(format!("name {other} is not a string"))),
        None => file
            .path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default(),
    };
    if !valid_name(&name) {
        return Err(skip(format!(
            "name `{name}` is not valid (letters, digits, _ . -; max 64)"
        )));
    }
    let name = match &file.namespace {
        Some(namespace) => format!("{namespace}:{name}"),
        None => name,
    };
    let mut field_warnings = Vec::new();
    let fields = match file.kind {
        Kind::Agent => agent_fields(front, body, file.primary, &mut field_warnings),
        Kind::Command => command_fields(front, body, &mut field_warnings),
    }
    .map_err(skip)?;
    warnings.extend(field_warnings.into_iter().map(|w| format!("{shown}: {w}")));
    if file.kind == Kind::Command && TUI_COMMANDS.contains(&name.as_str()) {
        warnings.push(format!(
            "{shown}: command '{name}' is shadowed in the TUI by its own /{name}"
        ));
    }
    let value = json!({ file.kind.key(): { name.clone(): fields } });
    Ok(MarkdownLayer { name, value })
}

fn unsupported(key: &str) -> String {
    format!("field `{key}` is not supported; ignored")
}

/// Frontmatter and body of an agent file → `AgentConfig` fields (B1 "Agent fields").
fn agent_fields(
    front: Map<String, Value>,
    body: &str,
    primary: bool,
    warnings: &mut Vec<String>,
) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    let mut permission = None;
    let mut alternative_prompt = None;
    let mut rules = Vec::new();
    for (key, value) in front {
        match key.as_str() {
            "name" => {}
            "description"
            | "temperature"
            | "top_p"
            | "steps"
            | "hidden"
            | "instructions"
            | "enable_thinking"
            | "parallel_tool_calls" => {
                out.insert(key, value);
            }
            "disable" | "disabled" => {
                out.insert("disable".into(), value);
            }
            "mode" => match value.as_str() {
                Some("primary" | "subagent" | "all") => {
                    out.insert(key, value);
                }
                _ => warnings.push(format!(
                    "field `mode` must be primary, subagent or all, not {value}; ignored"
                )),
            },
            "permission" | "permissions" => {
                if permission.replace(value).is_some() {
                    return Err("both `permission` and `permissions` are set".into());
                }
            }
            "model" => {
                if value.as_str() != Some("inherit") {
                    out.insert(key, value);
                }
            }
            "maxSteps" | "maxTurns" => {
                out.entry("steps").or_insert(value);
            }
            "tools" => rules.extend(tools_rules(&value, warnings)?),
            "disallowedTools" => rules.extend(disallowed_rules(&value, warnings)?),
            "prompt" | "system" => {
                alternative_prompt.get_or_insert((key, value));
            }
            _ if key.to_ascii_lowercase().contains("permission")
                || key.to_ascii_lowercase().contains("tools") =>
            {
                // Dropping it could leave the agent wider than its author wrote.
                return Err(format!(
                    "field `{key}` is not supported and could restrict tools"
                ));
            }
            _ => warnings.push(unsupported(&key)),
        }
    }
    if primary && !out.contains_key("mode") {
        out.insert("mode".into(), "primary".into());
    }
    let body = body.trim();
    match alternative_prompt {
        Some((key, _)) if !body.is_empty() => {
            warnings.push(format!("field `{key}` is ignored: the body is the prompt"))
        }
        Some((_, value)) => {
            out.insert("prompt".into(), value);
        }
        None => {}
    }
    if !body.is_empty() {
        out.insert("prompt".into(), body.into());
    }
    if let Some(permission) = combine(rules, permission)? {
        out.insert("permission".into(), permission);
    }
    Ok(out)
}

/// Frontmatter and body of a command file → `CommandConfig` fields (B1 "Command fields").
fn command_fields(
    front: Map<String, Value>,
    body: &str,
    warnings: &mut Vec<String>,
) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    let mut template = None;
    for (key, value) in front {
        match key.as_str() {
            "name" => {}
            "description" | "agent" => {
                out.insert(key, value);
            }
            "model" => {
                if value.as_str() != Some("inherit") {
                    out.insert(key, value);
                }
            }
            "template" => template = Some(value),
            _ => warnings.push(unsupported(&key)),
        }
    }
    let body = body.trim();
    match template {
        Some(_) if !body.is_empty() => {
            warnings.push("field `template` is ignored: the body is the template".into());
        }
        Some(value) => {
            out.insert("template".into(), value);
        }
        None => {}
    }
    if !body.is_empty() {
        out.insert("template".into(), body.into());
    }
    Ok(out)
}

/// Claude Code / OpenCode tool name → permission key (case-insensitive).
fn tool_key(name: &str) -> Option<&'static str> {
    Some(match name.to_ascii_lowercase().as_str() {
        "read" => "read",
        "edit" | "write" | "multiedit" | "notebookedit" => "edit",
        "bash" => "bash",
        "glob" => "glob",
        "grep" => "grep",
        "ls" | "list" => "list",
        "todowrite" => "todowrite",
        "webfetch" => "webfetch",
        "websearch" | "web_search" => "web_search",
        "task" | "agent" => "task",
        "skill" => "skill",
        _ => return None,
    })
}

type Rule = (&'static str, String, &'static str);

/// A list as an array of strings or a comma-separated string (`"Read, Grep"`).
fn entries(value: &Value, field: &str) -> Result<Vec<String>, String> {
    let wrong = || format!("`{field}` must be a list of tool names");
    match value {
        Value::String(s) => Ok(s
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect()),
        Value::Array(items) => items
            .iter()
            .map(|i| i.as_str().map(|s| s.trim().to_owned()).ok_or_else(wrong))
            .collect(),
        _ => Err(wrong()),
    }
}

/// `Bash(git:*)` → `("Bash", Some("git:*"))`.
fn split_entry(entry: &str) -> (&str, Option<&str>) {
    match entry.split_once('(') {
        Some((name, rest)) => (name.trim(), Some(rest.strip_suffix(')').unwrap_or(rest))),
        None => (entry, None),
    }
}

/// `tools`: an OpenCode map `{write: false}` or a Claude Code allowlist.
fn tools_rules(value: &Value, warnings: &mut Vec<String>) -> Result<Vec<Rule>, String> {
    if let Value::Object(map) = value {
        let mut rules = Vec::new();
        for (name, enabled) in map {
            match (tool_key(name), enabled) {
                (Some(key), Value::Bool(false)) => rules.push((key, "*".into(), "deny")),
                (Some(_), Value::Bool(true)) => {}
                (Some(_), other) => {
                    return Err(format!("`tools.{name}` must be true or false, not {other}"));
                }
                (None, _) => {
                    warnings.push(format!("`tools` entry `{name}` is not a hae tool; ignored"))
                }
            }
        }
        return Ok(rules);
    }
    let mut allowed = BTreeSet::new();
    let mut denied = BTreeSet::new();
    let mut prefixes = Vec::new();
    for entry in entries(value, "tools")? {
        match split_entry(&entry) {
            (name, _) if tool_key(name).is_none() => {
                warnings.push(format!(
                    "`tools` entry `{entry}` is not a hae tool; ignored"
                ));
            }
            (name, None) => {
                allowed.insert(tool_key(name).expect("checked above"));
            }
            (name, Some(arg)) => match (tool_key(name), arg.strip_suffix(":*")) {
                (Some("bash"), Some(prefix)) if !prefix.is_empty() => {
                    prefixes.push(prefix.to_owned())
                }
                (Some(key), _) => {
                    denied.insert(key);
                    warnings.push(format!(
                        "`tools` entry `{entry}`: only `Bash(<prefix>:*)` restrictions are \
                         supported; `{key}` denied"
                    ));
                }
                (None, _) => unreachable!("checked above"),
            },
        }
    }
    let mut rules: Vec<Rule> = TOOL_KEYS
        .iter()
        .filter(|key| denied.contains(*key) || !allowed.contains(*key))
        .map(|key| (*key, "*".to_owned(), "deny"))
        .collect();
    if !allowed.contains("bash") && !denied.contains("bash") {
        rules.extend(
            prefixes
                .into_iter()
                .map(|p| ("bash", format!("{p} *"), "allow")),
        );
    }
    Ok(rules)
}

/// `disallowedTools`: each listed tool denied; `Bash(<prefix>:*)` denies that prefix only.
fn disallowed_rules(value: &Value, warnings: &mut Vec<String>) -> Result<Vec<Rule>, String> {
    let mut rules = Vec::new();
    for entry in entries(value, "disallowedTools")? {
        let (name, arg) = split_entry(&entry);
        let Some(key) = tool_key(name) else {
            warnings.push(format!(
                "`disallowedTools` entry `{entry}` is not a hae tool; ignored"
            ));
            continue;
        };
        match arg.map(|a| a.strip_suffix(":*")) {
            None => rules.push((key, "*".into(), "deny")),
            Some(Some(prefix)) if key == "bash" && !prefix.is_empty() => {
                rules.push((key, format!("{prefix} *"), "deny"));
            }
            Some(_) => {
                warnings.push(format!(
                    "`disallowedTools` entry `{entry}`: only `Bash(<prefix>:*)` restrictions \
                     are supported; `{key}` denied"
                ));
                rules.push((key, "*".into(), "deny"));
            }
        }
    }
    Ok(rules)
}

/// `permission` in JSONC form with the `tools` rules placed before it. Rules are evaluated last
/// match wins, so a tools rule that a later `permission` rule of the same key fully covers (same
/// pattern, or `*`) is dropped; a key only in `tools` goes first. A key in both that follows a
/// wildcard key of `permission` cannot keep its order in one object: the file is refused.
fn combine(rules: Vec<Rule>, permission: Option<Value>) -> Result<Option<Value>, String> {
    let mut groups: Vec<(&str, Map<String, Value>)> = Vec::new();
    for (key, pattern, action) in rules {
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, patterns)) => {
                patterns.insert(pattern, action.into());
            }
            None => groups.push((key, Map::from_iter([(pattern, action.into())]))),
        }
    }
    let permission = match permission {
        _ if groups.is_empty() => return Ok(permission),
        None => Map::new(),
        Some(Value::Object(permission)) => permission,
        // An action for everything (or a value the schema will refuse) overrides every tools rule.
        Some(other) => return Ok(Some(other)),
    };
    let mut out: Map<String, Value> = groups
        .iter()
        .filter(|(key, _)| !permission.contains_key(*key))
        .map(|(key, patterns)| ((*key).to_owned(), Value::Object(patterns.clone())))
        .collect();
    let mut wildcard = false;
    for (key, value) in permission {
        let mut value = value;
        let shared = groups.iter().position(|(k, _)| *k == key);
        if let Some((_, tools)) = shared.map(|i| groups.remove(i)) {
            if wildcard {
                return Err(format!(
                    "`tools` rules for `{key}` cannot be placed before `permission`, which has a \
                     wildcard key before `{key}`"
                ));
            }
            if let Value::Object(patterns) = &value
                && !patterns.contains_key("*")
            {
                let mut merged: Map<String, Value> = tools
                    .into_iter()
                    .filter(|(p, _)| !patterns.contains_key(p))
                    .collect();
                merged.extend(patterns.clone());
                value = Value::Object(merged);
            }
        }
        wildcard |= key.contains(['*', '?']);
        out.insert(key, value);
    }
    Ok(Some(Value::Object(out)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PermissionConfig;
    use hae_protocol::{PermissionAction, PermissionRule};
    use serde::Deserialize;

    fn agent(text: &str) -> (Result<Value, String>, Vec<String>) {
        let (front, body) = crate::frontmatter::parse(text).unwrap();
        let mut warnings = Vec::new();
        let out = agent_fields(front, body, false, &mut warnings).map(Value::Object);
        (out, warnings)
    }

    fn rules(permission: &Value) -> Vec<(String, String, PermissionAction)> {
        PermissionConfig::deserialize(permission)
            .unwrap()
            .0
            .0
            .into_iter()
            .map(
                |PermissionRule {
                     permission,
                     pattern,
                     action,
                 }| (permission, pattern, action),
            )
            .collect()
    }

    fn r(key: &str, pattern: &str, action: PermissionAction) -> (String, String, PermissionAction) {
        (key.into(), pattern.into(), action)
    }

    #[test]
    fn agent_field_mapping() {
        let (out, warnings) = agent(
            "---\nname: x\ndescription: d\nmode: subagent\ntemperature: 0.2\ntop_p: 0.9\n\
             steps: 30\nhidden: true\ndisabled: false\nenable_thinking: false\n\
             parallel_tool_calls: true\ninstructions: false\n\
             model: nvidia/nemotron-3-super-120b-a12b\ncolor: red\n---\n\
             \n  Body text.\n\n",
        );
        assert_eq!(
            out.unwrap(),
            json!({
                "description": "d", "mode": "subagent", "temperature": 0.2, "top_p": 0.9,
                "steps": 30, "hidden": true, "disable": false, "enable_thinking": false,
                "parallel_tool_calls": true, "model": "nvidia/nemotron-3-super-120b-a12b",
                "instructions": false, "prompt": "Body text.",
            })
        );
        assert_eq!(warnings, ["field `color` is not supported; ignored"]);
    }

    #[test]
    fn agent_aliases_and_bad_values() {
        let (out, _) = agent("---\nmaxTurns: 5\nmodel: inherit\nsystem: S\n---\n");
        assert_eq!(out.unwrap(), json!({"steps": 5, "prompt": "S"}));
        let (out, _) = agent("---\nmaxSteps: 7\n---\n");
        assert_eq!(out.unwrap(), json!({"steps": 7}));
        let (out, _) = agent("---\nmaxSteps: 7\nsteps: 3\n---\n");
        assert_eq!(out.unwrap(), json!({"steps": 3}));
        let (out, warnings) = agent("---\nprompt: P\nmode: sometimes\n---\nbody\n");
        assert_eq!(out.unwrap(), json!({"prompt": "body"}));
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        let (out, _) = agent("---\npermissions:\n  edit: deny\n---\n");
        assert_eq!(out.unwrap(), json!({"permission": {"edit": "deny"}}));
        let (out, _) = agent("---\npermission: allow\npermissions: allow\n---\n");
        assert!(out.unwrap_err().contains("both"));
        for field in ["permissionMode", "allowedTools"] {
            let (out, _) = agent(&format!("---\n{field}: x\n---\n"));
            assert!(out.unwrap_err().contains(field));
        }
    }

    #[test]
    fn mode_directories_default_to_primary() {
        let (front, body) = crate::frontmatter::parse("x").unwrap();
        let out = agent_fields(front, body, true, &mut Vec::new()).unwrap();
        assert_eq!(
            Value::Object(out),
            json!({"mode": "primary", "prompt": "x"})
        );
        let (front, body) = crate::frontmatter::parse("---\nmode: subagent\n---\n").unwrap();
        let out = agent_fields(front, body, true, &mut Vec::new()).unwrap();
        assert_eq!(Value::Object(out), json!({"mode": "subagent"}));
    }

    #[test]
    fn command_field_mapping() {
        let (front, body) = crate::frontmatter::parse(
            "---\ndescription: d\nagent: plan\nmodel: inherit\nsubtask: true\ntemplate: T\n---\n",
        )
        .unwrap();
        let mut warnings = Vec::new();
        let out = command_fields(front, body, &mut warnings).unwrap();
        assert_eq!(
            Value::Object(out),
            json!({"description": "d", "agent": "plan", "template": "T"})
        );
        assert_eq!(warnings, ["field `subtask` is not supported; ignored"]);
    }

    #[test]
    fn tools_allowlist_denies_every_other_tool() {
        use PermissionAction::{Allow, Deny};
        let (out, warnings) = agent("---\ntools: Read, grep, WebSearch, Browser, mcp__x__y\n---\n");
        let out = out.unwrap();
        // `WebSearch` maps to `web_search` (WE9); `Browser` has no equivalent.
        let expected: Vec<_> = TOOL_KEYS
            .iter()
            .filter(|k| !matches!(**k, "read" | "grep" | "web_search"))
            .map(|k| r(k, "*", Deny))
            .collect();
        assert_eq!(rules(&out["permission"]), expected);
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        // `Write` maps to `edit`, `LS` to `list`, `Agent` to `task`.
        let (out, _) = agent(
            "---\ntools: [Write, LS, Agent, Bash, Glob, TodoWrite, WebFetch, WebSearch, Skill, Read, Grep]\n---\n",
        );
        assert!(out.unwrap().get("permission").is_none());
        let (out, _) = agent("---\ntools: [Read, \"Bash(git:*)\", \"Bash(cargo test:*)\"]\n---\n");
        let got = rules(&out.unwrap()["permission"]);
        assert!(got.contains(&r("bash", "*", Deny)));
        assert!(got.contains(&r("bash", "git *", Allow)));
        assert!(got.contains(&r("bash", "cargo test *", Allow)));
        assert!(
            got.iter().position(|x| *x == r("bash", "*", Deny))
                < got.iter().position(|x| *x == r("bash", "git *", Allow))
        );
    }

    #[test]
    fn unknown_parenthesised_entry_fails_closed() {
        let (out, warnings) = agent("---\ntools: [Read, \"Edit(src/**)\", \"Read(x)\"]\n---\n");
        let got = rules(&out.unwrap()["permission"]);
        assert!(got.contains(&r("edit", "*", PermissionAction::Deny)));
        assert!(
            got.contains(&r("read", "*", PermissionAction::Deny)),
            "{got:?}"
        );
        assert_eq!(warnings.len(), 2, "{warnings:?}");
    }

    #[test]
    fn tools_map_and_disallowed_tools() {
        use PermissionAction::Deny;
        let (out, _) = agent("---\ntools:\n  write: false\n  bash: true\n---\n");
        assert_eq!(rules(&out.unwrap()["permission"]), [r("edit", "*", Deny)]);
        let (out, _) = agent("---\ntools:\n  write: maybe\n---\n");
        assert!(out.is_err());
        let (out, _) = agent("---\ndisallowedTools: [Write, \"Bash(rm:*)\"]\n---\n");
        assert_eq!(
            rules(&out.unwrap()["permission"]),
            [r("edit", "*", Deny), r("bash", "rm *", Deny)]
        );
    }

    #[test]
    fn tools_rules_come_before_the_file_permission() {
        use PermissionAction::{Allow, Ask, Deny};
        // `bash` in both: tools' `*` deny stays first, the file's `git *` after it.
        let (out, _) = agent(
            "---\ntools: [Read, \"Bash(ls:*)\"]\npermission:\n  edit: ask\n  bash:\n    \"git *\": allow\n---\n",
        );
        let got = rules(&out.unwrap()["permission"]);
        let bash: Vec<_> = got.iter().filter(|r| r.0 == "bash").cloned().collect();
        assert_eq!(
            bash,
            [
                r("bash", "*", Deny),
                r("bash", "ls *", Allow),
                r("bash", "git *", Allow)
            ]
        );
        // The file's `edit: ask` replaces tools' dead `edit * deny`.
        assert_eq!(
            got.iter().filter(|r| r.0 == "edit").collect::<Vec<_>>(),
            [&r("edit", "*", Ask)]
        );
        // A string permission overrides every tools rule.
        let (out, _) = agent("---\ntools: [Read]\npermission: ask\n---\n");
        assert_eq!(out.unwrap()["permission"], json!("ask"));
        // A shared key after a wildcard key cannot keep its order.
        let (out, _) =
            agent("---\ntools: [Read]\npermission:\n  \"*\": deny\n  bash: allow\n---\n");
        assert!(out.unwrap_err().contains("wildcard"));
    }

    #[test]
    fn names() {
        for ok in ["review", "a", "x.y-z_1", &"a".repeat(64)] {
            assert!(valid_name(ok), "{ok}");
        }
        for bad in ["", "My Agent", "-x", "a/b", "a:b", &"a".repeat(65)] {
            assert!(!valid_name(bad), "{bad}");
        }
    }
}
