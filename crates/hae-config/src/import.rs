//! MC5: MCP servers defined by other tools (Claude Code, Claude Desktop, Cursor, VS Code,
//! OpenCode, Codex, Hermes), translated into hae's `mcp.<name>` shape.
//!
//! Another tool's file is untrusted input: it is size-capped, parsed by a parser with a nesting
//! limit (JSONC, TOML) or by a YAML event reader that refuses anchors, aliases and tags, and only
//! a fixed set of keys is read. Nothing here starts a server or reads any other file. Every
//! string in a [`Report`] is the source's text: a caller escapes it before showing it.
//!
//! Variables: `${VAR}`, `${VAR:-default}` (default dropped), `${env:VAR}` and `${userHome}`
//! become `{env:…}`; VS Code's `${input:id}` becomes `{env:ID}`; `${workspaceFolder}` is the
//! project root for a project file and refuses the server elsewhere; any other `${…}` or a
//! `{file:}` refuses it.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

/// Largest file read: `~/.claude.json` keeps project history and grows to megabytes.
pub const MAX_BYTES: u64 = 16 << 20;
/// Largest project file (`.mcp.json` …) read at every start.
pub const MAX_PROJECT_BYTES: u64 = 1 << 20;
const MAX_DEPTH: usize = 64;
const MAX_SERVERS: usize = 200;

/// A tool whose MCP servers `hae mcp import --from <tool>` reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    ClaudeCode,
    ClaudeDesktop,
    Cursor,
    Vscode,
    Opencode,
    Codex,
    Hermes,
}

impl Tool {
    pub const ALL: [Tool; 7] = [
        Tool::ClaudeCode,
        Tool::ClaudeDesktop,
        Tool::Cursor,
        Tool::Vscode,
        Tool::Opencode,
        Tool::Codex,
        Tool::Hermes,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Tool::ClaudeCode => "claude-code",
            Tool::ClaudeDesktop => "claude-desktop",
            Tool::Cursor => "cursor",
            Tool::Vscode => "vscode",
            Tool::Opencode => "opencode",
            Tool::Codex => "codex",
            Tool::Hermes => "hermes",
        }
    }

    pub fn from_name(name: &str) -> Option<Tool> {
        Tool::ALL.into_iter().find(|t| t.name() == name)
    }

    /// The user-level files the tool keeps its servers in (existing or not), under `home`.
    /// Hermes has none: its `config.yaml` is read only from a path the user gives.
    pub fn user_files(self, home: &Path) -> Vec<PathBuf> {
        // shortcut: fixed default locations; CODEX_HOME, XDG_CONFIG_HOME and VS Code's
        // settings.json `mcp` key are not read. `--from <path>` covers them.
        let app = if cfg!(target_os = "macos") {
            home.join("Library/Application Support")
        } else if cfg!(windows) {
            home.join("AppData/Roaming")
        } else {
            home.join(".config")
        };
        match self {
            Tool::ClaudeCode => vec![home.join(".claude.json")],
            Tool::ClaudeDesktop => vec![app.join("Claude/claude_desktop_config.json")],
            Tool::Cursor => vec![home.join(".cursor/mcp.json")],
            Tool::Vscode => vec![app.join("Code/User/mcp.json")],
            Tool::Opencode => vec![
                home.join(".config/opencode/opencode.json"),
                home.join(".config/opencode/opencode.jsonc"),
            ],
            Tool::Codex => vec![home.join(".codex/config.toml")],
            Tool::Hermes => Vec::new(),
        }
    }
}

/// The project files of other tools read as project servers (pending until approved), in this
/// order: Claude Code's, Cursor's, VS Code's.
pub const PROJECT_FILES: [&str; 3] = [".mcp.json", ".cursor/mcp.json", ".vscode/mcp.json"];

/// How a file is read.
#[derive(Debug, Clone, Default)]
pub struct Context {
    /// Some(project root) for a project file: `${workspaceFolder}` becomes this path.
    pub workspace: Option<PathBuf>,
    /// Claude Code's local-scope servers (`projects.<path>.mcpServers` of `~/.claude.json`) are
    /// read for these paths.
    pub local: Vec<PathBuf>,
}

/// One server, in hae's shape (`{"type": "local"|"remote", …}`).
#[derive(Debug, Clone, PartialEq)]
pub struct Imported {
    pub name: String,
    pub entry: Value,
    /// What changed on the way (renamed, variable translated, default dropped, …).
    pub notes: Vec<String>,
}

/// What one file holds.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    pub servers: Vec<Imported>,
    /// `(name as written, reason)` of each server not imported.
    pub skipped: Vec<(String, String)>,
}

/// Read the servers of `path` (JSON or JSONC; `.toml` as Codex; `.yaml`/`.yml` as Hermes),
/// refusing a file above `max_bytes`.
pub fn read(path: &Path, max_bytes: u64, ctx: &Context) -> Result<Report, String> {
    // T90-002: opened once and read through what was opened; a project file (`workspace`) that
    // is, as opened, outside the project is not read.
    // fix-T91r: the one door (the root as opened, the no-read places).
    let (file, _) = crate::opened::open_judged(ctx.workspace.as_deref(), path, true)
        .map_err(|e| e.to_string())?;
    let bytes = crate::opened::read_at_most(&file, max_bytes + 1).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > max_bytes {
        return Err(format!("larger than {max_bytes} bytes; not read"));
    }
    let text = String::from_utf8(bytes).map_err(|e| e.to_string())?;
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let root = match ext {
        "toml" => parse_toml(&text)?,
        "yaml" | "yml" => parse_yaml(&text)?,
        _ => jsonc_parser::parse_to_serde_value(&text, &Default::default())
            .map_err(|e| e.to_string())?,
    };
    Ok(convert(&root, ctx))
}

/// The servers of a parsed file (any of the formats).
pub fn convert(root: &Value, ctx: &Context) -> Report {
    let mut report = Report::default();
    let mut found: Vec<(&String, &Value, Option<String>)> = Vec::new();
    // Claude Code's local scope first: it wins over the user scope in Claude Code too.
    for dir in &ctx.local {
        let key = dir.to_string_lossy();
        if let Some(map) = root
            .get("projects")
            .and_then(|p| p.get(key.as_ref()))
            .and_then(|p| p.get("mcpServers"))
            .and_then(Value::as_object)
        {
            let note = format!("Claude Code local scope of {key}");
            found.extend(map.iter().map(|(n, v)| (n, v, Some(note.clone()))));
        }
    }
    let mcp = root.get("mcp");
    let sections = [
        root.get("mcpServers"),
        root.get("servers"),
        root.get("mcp_servers"),
        mcp.and_then(|m| m.get("servers")).or(mcp),
    ];
    if let Some(map) = sections.into_iter().flatten().find_map(Value::as_object) {
        found.extend(map.iter().map(|(n, v)| (n, v, None)));
    }
    for (raw, value, note) in found {
        if report.servers.len() >= MAX_SERVERS {
            report
                .skipped
                .push((raw.clone(), format!("more than {MAX_SERVERS} servers")));
            continue;
        }
        let name = clean_name(raw);
        if name.is_empty() {
            report
                .skipped
                .push((raw.clone(), "no usable name".to_owned()));
            continue;
        }
        if report.servers.iter().any(|s| s.name == name) {
            report
                .skipped
                .push((raw.clone(), format!("{name} is already listed above")));
            continue;
        }
        match server(value, ctx) {
            Ok((entry, mut notes)) => {
                if name != *raw {
                    notes.insert(0, format!("renamed from {raw}"));
                }
                notes.extend(note);
                report.servers.push(Imported { name, entry, notes });
            }
            Err(reason) => report.skipped.push((raw.clone(), reason)),
        }
    }
    report
}

/// Letters, digits, `_` and `-` (what `hae mcp add` accepts), at most 64 characters.
fn clean_name(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '-'
            }
        })
        .take(64)
        .collect::<String>()
        .trim_matches('-')
        .to_owned()
}

/// One server entry of any format → hae's entry and the notes.
fn server(value: &Value, ctx: &Context) -> Result<(Value, Vec<String>), String> {
    let obj = value.as_object().ok_or("not an object")?;
    let mut notes = Vec::new();
    let text = |key: &str| obj.get(key).and_then(Value::as_str);
    let flag = |key: &str| obj.get(key).and_then(Value::as_bool);
    let kind = text("type").unwrap_or("");
    let mut out = Map::new();
    let command = obj.get("command").filter(|c| !c.is_null());
    if let (Some(url), None) = (text("url"), command) {
        if !matches!(
            kind,
            "" | "http" | "streamable-http" | "streamableHttp" | "remote" | "sse"
        ) {
            return Err(format!("unknown transport {kind}"));
        }
        if kind == "sse" {
            notes.push(
                "legacy SSE transport: imported as streamable HTTP, it may not connect".into(),
            );
        }
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return Err("the URL is not http(s)".to_owned());
        }
        out.insert("type".into(), "remote".into());
        out.insert("url".into(), url.into());
        let mut headers = strings(obj.get("headers"))?;
        headers.extend(strings(obj.get("http_headers"))?);
        // Codex: a header from a variable, and the bearer token's variable.
        for (header, var) in strings(obj.get("env_http_headers"))? {
            let var = env_var(var.as_str().unwrap_or_default())?;
            headers.insert(header, format!("{{env:{var}}}").into());
        }
        if let Some(var) = text("bearer_token_env_var") {
            headers.insert(
                "Authorization".into(),
                format!("Bearer {{env:{}}}", env_var(var)?).into(),
            );
        }
        if !headers.is_empty() {
            out.insert("headers".into(), Value::Object(headers));
        }
    } else if let Some(command) = command {
        if !matches!(kind, "" | "stdio" | "local") {
            return Err(format!("unknown transport {kind}"));
        }
        let mut argv = match command {
            Value::String(program) => vec![program.clone()],
            other => list(Some(other))?,
        };
        argv.extend(list(obj.get("args"))?);
        if argv.first().is_none_or(|p| p.trim().is_empty()) {
            return Err("an empty command".to_owned());
        }
        out.insert("type".into(), "local".into());
        out.insert("command".into(), argv.into());
        let mut env = strings(obj.get("env"))?;
        env.extend(strings(obj.get("environment"))?);
        // Codex: variables passed through from your environment.
        for var in list(obj.get("env_vars"))? {
            env.insert(env_var(&var)?.to_owned(), format!("{{env:{var}}}").into());
        }
        if !env.is_empty() {
            out.insert("environment".into(), Value::Object(env));
        }
        if let Some(cwd) = text("cwd") {
            if Path::new(cwd).is_absolute() {
                out.insert("cwd".into(), cwd.into());
            } else {
                notes.push(format!("working directory {cwd} dropped (not absolute)"));
            }
        }
        if obj.contains_key("envFile") {
            notes.push("envFile not imported: set those variables yourself".to_owned());
        }
    } else {
        return Err("neither a command nor a URL".to_owned());
    }
    if flag("enabled") == Some(false) || flag("disabled") == Some(true) {
        out.insert("enabled".into(), false.into());
    }
    let tools = obj.get("tools");
    for (key, sources) in [
        (
            "include",
            [
                tools.and_then(|t| t.get("include")),
                obj.get("enabled_tools"),
            ],
        ),
        (
            "exclude",
            [
                tools.and_then(|t| t.get("exclude")),
                obj.get("disabled_tools"),
            ],
        ),
    ] {
        let mut globs = Vec::new();
        for source in sources {
            globs.extend(list(source)?);
        }
        if !globs.is_empty() {
            out.insert(key.into(), globs.into());
        }
    }
    for (key, sources) in [
        (
            "startup_timeout_ms",
            ["startup_timeout_sec", "connect_timeout"],
        ),
        ("tool_timeout_ms", ["tool_timeout_sec", "timeout"]),
    ] {
        if let Some(secs) = sources
            .iter()
            .find_map(|s| obj.get(*s).and_then(Value::as_f64))
            .filter(|s| *s > 0.0 && *s <= 86_400.0)
        {
            out.insert(key.into(), ((secs * 1000.0) as u64).into());
        }
    }
    let mut entry = Value::Object(out);
    translate_all(&mut entry, ctx.workspace.as_deref(), &mut notes)?;
    serde_json::from_value::<crate::McpServerConfig>(entry.clone()).map_err(|e| {
        let e = hae_protocol::text::hide_credentials(&e.to_string());
        format!("not a valid server: {e}")
    })?;
    Ok((entry, notes))
}

/// An array of strings (missing → empty).
fn list(value: Option<&Value>) -> Result<Vec<String>, String> {
    match value {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| scalar(v).ok_or_else(|| "a list holds a non-text value".to_owned()))
            .collect(),
        Some(_) => Err("expected a list".to_owned()),
    }
}

/// An object of strings (numbers and booleans as text; missing → empty).
fn strings(value: Option<&Value>) -> Result<Map<String, Value>, String> {
    match value {
        None | Some(Value::Null) => Ok(Map::new()),
        Some(Value::Object(map)) => map
            .iter()
            .map(|(k, v)| match scalar(v) {
                Some(text) if !k.trim().is_empty() => Ok((k.clone(), text.into())),
                _ => Err(format!("{k}: expected a text value")),
            })
            .collect(),
        Some(_) => Err("expected an object".to_owned()),
    }
}

fn scalar(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// A variable name: letters, digits and `_`, not starting with a digit.
fn env_var(name: &str) -> Result<&str, String> {
    let ok = name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && name.chars().next().is_some_and(|c| !c.is_ascii_digit());
    if ok {
        Ok(name)
    } else {
        Err(format!("{name} is not a variable name"))
    }
}

/// [`translate`] every string of `value`.
fn translate_all(
    value: &mut Value,
    workspace: Option<&Path>,
    notes: &mut Vec<String>,
) -> Result<(), String> {
    match value {
        Value::String(text) => *text = translate(text, workspace, notes)?,
        Value::Array(items) => {
            for item in items {
                translate_all(item, workspace, notes)?;
            }
        }
        Value::Object(map) => {
            for item in map.values_mut() {
                translate_all(item, workspace, notes)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// The other tools' variable syntax → `{env:NAME}` (see the module docs).
pub fn translate(
    text: &str,
    workspace: Option<&Path>,
    notes: &mut Vec<String>,
) -> Result<String, String> {
    if text.contains("{file:") {
        return Err(
            "reads its value from a file; add it in the web page, Settings › Connections"
                .to_owned(),
        );
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let tail = &rest[start + 2..];
        let end = tail.find('}').ok_or("an unclosed ${")?;
        let inner = &tail[..end];
        if let Some(id) = inner.strip_prefix("input:") {
            let name: String = id
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() {
                        c.to_ascii_uppercase()
                    } else {
                        '_'
                    }
                })
                .collect();
            let name = env_var(&name)?;
            notes.push(format!(
                "the prompt ${{input:{id}}} became {{env:{name}}}: set {name}"
            ));
            out.push_str(&format!("{{env:{name}}}"));
        } else if inner == "userHome" {
            out.push_str("{env:HOME}");
        } else if inner == "workspaceFolder" || inner == "workspaceRoot" {
            let root = workspace.ok_or(format!(
                "uses ${{{inner}}} (a project path); add it in the web page, Settings › Connections"
            ))?;
            out.push_str(&root.to_string_lossy());
        } else {
            let var = inner.strip_prefix("env:").unwrap_or(inner);
            let (var, default) = match var.split_once(":-") {
                Some((v, d)) => (v, Some(d)),
                None => (var, None),
            };
            let var = env_var(var)
                .map_err(|_| format!("uses ${{{inner}}}, which hae cannot translate"))?;
            if default.is_some() {
                notes.push(format!("the default of ${{{var}}} dropped"));
            }
            out.push_str(&format!("{{env:{var}}}"));
        }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// Codex's `config.toml` as JSON (toml_edit has its own nesting limit).
fn parse_toml(text: &str) -> Result<Value, String> {
    let doc: toml_edit::DocumentMut = text.parse().map_err(|e: toml_edit::TomlError| {
        // T45-007: the error's Display quotes the source line (a token, say): position and message only.
        let at = e.span().map_or(0, |s| s.start).min(text.len());
        let before = &text.as_bytes()[..at];
        let line = before.iter().filter(|b| **b == b'\n').count() + 1;
        let column = at
            - before
                .iter()
                .rposition(|b| *b == b'\n')
                .map_or(0, |i| i + 1)
            + 1;
        format!(
            "TOML parse error at line {line}, column {column}: {}",
            e.message().trim()
        )
    })?;
    Ok(toml_table(doc.as_table()))
}

/// T45-006: `yaml-rust` builds block collections by recursion with no depth limit, before the
/// event builder's cap sees them, so a deep file would overflow the stack. Block nesting needs
/// either more indentation or another indicator (`- `, `? `, `: `) on the same line: capping both
/// per line bounds the depth (flow collections are capped by the parser itself).
fn yaml_too_deep(text: &str) -> bool {
    const MAX_INDENT: usize = 128;
    const MAX_MARKS: usize = 32;
    text.split(['\n', '\r']).any(|line| {
        let rest = line.trim_start_matches([' ', '\t']);
        let marks = ["- ", "? ", ": ", "-\t", "?\t", ":\t"]
            .iter()
            .map(|m| rest.matches(m).count())
            .sum::<usize>();
        line.len() - rest.len() > MAX_INDENT || marks > MAX_MARKS
    })
}

fn toml_table(table: &toml_edit::Table) -> Value {
    Value::Object(
        table
            .iter()
            .filter_map(|(k, item)| Some((k.to_owned(), toml_item(item)?)))
            .collect(),
    )
}

fn toml_item(item: &toml_edit::Item) -> Option<Value> {
    match item {
        toml_edit::Item::None => None,
        toml_edit::Item::Value(v) => Some(toml_value(v)),
        toml_edit::Item::Table(t) => Some(toml_table(t)),
        toml_edit::Item::ArrayOfTables(a) => Some(a.iter().map(toml_table).collect()),
    }
}

fn toml_value(value: &toml_edit::Value) -> Value {
    use toml_edit::Value as T;
    match value {
        T::String(s) => s.value().clone().into(),
        T::Integer(i) => (*i.value()).into(),
        T::Float(f) => serde_json::Number::from_f64(*f.value()).map_or(Value::Null, Value::Number),
        T::Boolean(b) => (*b.value()).into(),
        T::Datetime(d) => d.value().to_string().into(),
        T::Array(a) => a.iter().map(toml_value).collect(),
        T::InlineTable(t) => Value::Object(
            t.iter()
                .map(|(k, v)| (k.to_owned(), toml_value(v)))
                .collect(),
        ),
    }
}

/// Hermes' `config.yaml` as JSON: the first document only, plain block and flow collections
/// and scalars. Anchors, aliases and tags are refused (no alias expansion), nesting is capped.
fn parse_yaml(text: &str) -> Result<Value, String> {
    use yaml_rust::parser::{Event, EventReceiver, Parser};
    use yaml_rust::scanner::TScalarStyle;

    #[derive(Default)]
    struct Builder {
        /// Open collections; a mapping's pending key beside it.
        stack: Vec<(Value, Option<String>)>,
        root: Option<Value>,
        error: Option<String>,
    }
    impl Builder {
        fn add(&mut self, value: Value) {
            match self.stack.last_mut() {
                None => self.root = Some(value),
                Some((Value::Array(items), _)) => items.push(value),
                Some((Value::Object(map), key)) => match key.take() {
                    Some(k) => {
                        map.insert(k, value);
                    }
                    None => match scalar(&value) {
                        Some(k) => *key = Some(k),
                        None => self.error = Some("a mapping key is not text".to_owned()),
                    },
                },
                Some(_) => {}
            }
        }
    }
    impl EventReceiver for Builder {
        fn on_event(&mut self, ev: Event) {
            if self.error.is_some() || self.root.is_some() {
                return;
            }
            match ev {
                Event::Alias(_) => self.error = Some("YAML aliases are not read".to_owned()),
                Event::Scalar(_, _, anchor, tag) if anchor != 0 || tag.is_some() => {
                    self.error = Some("YAML anchors and tags are not read".to_owned())
                }
                Event::SequenceStart(anchor) | Event::MappingStart(anchor) if anchor != 0 => {
                    self.error = Some("YAML anchors are not read".to_owned())
                }
                Event::SequenceStart(_) | Event::MappingStart(_)
                    if self.stack.len() >= MAX_DEPTH =>
                {
                    self.error = Some("nested too deeply".to_owned())
                }
                Event::SequenceStart(_) => self.stack.push((Value::Array(Vec::new()), None)),
                Event::MappingStart(_) => self.stack.push((Value::Object(Map::new()), None)),
                Event::SequenceEnd | Event::MappingEnd => {
                    if let Some((value, _)) = self.stack.pop() {
                        self.add(value);
                    }
                }
                Event::Scalar(text, style, _, _) => {
                    let value = if style != TScalarStyle::Plain {
                        Value::String(text)
                    } else {
                        match text.as_str() {
                            "true" | "True" | "TRUE" => true.into(),
                            "false" | "False" | "FALSE" => false.into(),
                            "null" | "Null" | "NULL" | "~" | "" => Value::Null,
                            t => t
                                .parse::<i64>()
                                .map(Value::from)
                                .ok()
                                .or_else(|| {
                                    t.parse::<f64>()
                                        .ok()
                                        .filter(|f| f.is_finite())
                                        .and_then(serde_json::Number::from_f64)
                                        .map(Value::Number)
                                })
                                .unwrap_or(Value::String(text)),
                        }
                    };
                    self.add(value);
                }
                _ => {}
            }
        }
    }

    if yaml_too_deep(text) {
        return Err("nested too deeply".to_owned());
    }
    let mut builder = Builder::default();
    Parser::new(text.chars())
        .load(&mut builder, false)
        .map_err(|e| e.to_string())?;
    if let Some(error) = builder.error {
        return Err(error);
    }
    Ok(builder.root.unwrap_or(Value::Null))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variables_translate_or_refuse() {
        let mut notes = Vec::new();
        let t = |s: &str, n: &mut Vec<String>| translate(s, None, n);
        assert_eq!(
            t("Bearer ${TOKEN}", &mut notes).unwrap(),
            "Bearer {env:TOKEN}"
        );
        assert_eq!(
            t("${env:A}/${B:-x}", &mut notes).unwrap(),
            "{env:A}/{env:B}"
        );
        assert_eq!(t("${userHome}/x", &mut notes).unwrap(), "{env:HOME}/x");
        assert_eq!(t("${input:api-key}", &mut notes).unwrap(), "{env:API_KEY}");
        assert!(notes.iter().any(|n| n.contains("default of ${B}")));
        assert!(t("${workspaceFolder}", &mut notes).is_err());
        assert_eq!(
            translate("${workspaceFolder}/s", Some(Path::new("/p")), &mut notes).unwrap(),
            "/p/s"
        );
        assert!(t("${command:x}", &mut notes).is_err());
        assert!(t("{file:/etc/passwd}", &mut notes).is_err());
        assert!(t("${A", &mut notes).is_err());
    }

    #[test]
    fn yaml_refuses_aliases_tags_and_depth() {
        assert!(parse_yaml("a: &x 1\nb: *x\n").is_err());
        assert!(parse_yaml("a: !!str 1\n").is_err());
        let deep = format!("{}{}", "[".repeat(200), "]".repeat(200));
        assert!(parse_yaml(&deep).is_err());
        // T45-006: block nesting by indicators, by indentation, and both at the limits parse safely.
        for deep in [
            format!("{}x\n", "- ".repeat(200_000)),
            format!("{}x\n", "? ".repeat(200_000)),
            (0..3000)
                .map(|i| format!("{}k{i}:\n", " ".repeat(i)))
                .collect::<String>(),
            format!("{}x\n", "-\t".repeat(200_000)),
            (0..3000)
                .map(|i| format!("{}-\r", " ".repeat(i)))
                .collect::<String>(),
        ] {
            assert_eq!(parse_yaml(&deep).unwrap_err(), "nested too deeply");
        }
        // At the pre-scan's limits the parser runs and the builder's 64-level cap answers (no overflow);
        // ordinary depth parses.
        let edge: String = (0..=128)
            .map(|i| format!("{}k{i}:\n", " ".repeat(i)))
            .collect();
        assert_eq!(parse_yaml(&edge).unwrap_err(), "nested too deeply");
        let fine: String = (0..60)
            .map(|i| format!("{}k{i}:\n", " ".repeat(i)))
            .collect();
        assert!(parse_yaml(&fine).is_ok());
        assert!(parse_yaml(&format!("{}x\n", "- ".repeat(32))).is_ok());
        // A TOML error names the position, never the line (T45-007).
        let err = parse_toml("a = \"ghp_SECRET\"\na = \"ghp_SECRET\"\n").unwrap_err();
        assert!(
            err.starts_with("TOML parse error at line 2, column 1:"),
            "{err}"
        );
        assert!(!err.contains("ghp_SECRET"), "{err}");
        let ok = parse_yaml(
            "mcp_servers:\n  a:\n    command: npx\n    args: [\"-y\", x]\n    enabled: false\n",
        )
        .unwrap();
        assert_eq!(ok["mcp_servers"]["a"]["args"][1], "x");
        assert_eq!(ok["mcp_servers"]["a"]["enabled"], false);
    }

    #[test]
    fn names_are_cleaned_and_clashes_skipped() {
        let root = serde_json::json!({"mcpServers": {
            "my server!": {"command": "a"},
            "my-server": {"command": "b"},
            "": {"command": "c"},
            "web": {"url": "ftp://x"},
        }});
        let report = convert(&root, &Context::default());
        assert_eq!(report.servers.len(), 1);
        assert_eq!(report.servers[0].name, "my-server");
        assert_eq!(report.skipped.len(), 3);
    }
}
