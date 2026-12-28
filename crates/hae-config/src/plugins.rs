//! Plugins (design `V0.1-EXTENSIONS.md` B5): a directory bundling agents, commands, skills,
//! hooks, MCP and LSP servers. A plugin brings no in-process code, and its manifest's `config`
//! is cut to a whitelist so it cannot change permissions, the provider or the prompt.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::ConfigOrigin;

/// Highest `hae_plugin` format version this hae reads.
const FORMAT_VERSION: u64 = 1;
/// `config` keys a plugin may set; `lsp` only through `lsp.servers`.
const CONFIG_KEYS: &[&str] = &["agent", "command", "mcp", "hooks", "lsp"];
/// The parts of a plugin directory hae reads (markdown as in the global dir, skills, manifests).
const READ_PARTS: &[&str] = &[
    "plugin.jsonc",
    "plugin.json",
    ".claude-plugin",
    "agents",
    "agent",
    "commands",
    "command",
    "skills",
];
/// Levels below a read part searched for a path that resolves outside a project plugin (skill
/// directories 4 deep, their files 3 deep).
const MAX_DEPTH: usize = 8;

/// One plugin in effect, for `hae extensions` and the engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginInfo {
    pub name: String,
    /// The manifest's `version`, informational.
    pub version: Option<String>,
    pub dir: PathBuf,
    /// The origin of its location: a project plugin (or one a project layer lists) is project code.
    pub origin: ConfigOrigin,
    /// What it contributes, among `agent`, `command`, `skill`, `hook`, `mcp`, `lsp`.
    pub kinds: Vec<&'static str>,
}

/// Substitutes `{env:}`/`{file:}` in a plugin's `config`, relative to its directory, by its
/// origin (a project plugin's as a project layer's, limited to the plugin directory).
pub(crate) type Substitute<'a> =
    &'a mut dyn FnMut(&mut Value, &Path, ConfigOrigin) -> Result<(), crate::ConfigError>;

/// A plugin read from disk, before it is applied.
#[derive(Debug)]
pub(crate) struct Plugin {
    pub info: PluginInfo,
    pub manifest: PathBuf,
    /// The whitelisted, substituted `config` (native plugins only).
    pub config: Option<Value>,
}

/// The subdirectories of `parent` (a `plugins/` directory), sorted.
pub(crate) fn plugin_dirs(parent: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    dirs
}

/// Read the plugin in `dir`: `plugin.jsonc`, `plugin.json` or a Claude Code
/// `.claude-plugin/plugin.json`. `None` = skipped with a warning. A project plugin must resolve
/// inside `project_root`, and nothing it holds may resolve outside its own directory.
pub(crate) fn read_plugin(
    dir: &Path,
    origin: ConfigOrigin,
    project_root: &Path,
    substitute: Substitute,
    shown: &dyn Fn(&Path) -> String,
    disabled: &BTreeSet<(&str, bool)>,
    warnings: &mut Vec<String>,
) -> Option<Plugin> {
    let project = origin == ConfigOrigin::Project;
    if project && !crate::load::within(project_root, dir) {
        warnings.push(format!(
            "{}: resolves outside the project; plugin ignored",
            shown(dir)
        ));
        return None;
    }
    let Some(manifest) = ["plugin.jsonc", "plugin.json", ".claude-plugin/plugin.json"]
        .iter()
        .map(|name| dir.join(name))
        .find(|path| path.is_file())
    else {
        warnings.push(format!(
            "{}: no plugin.jsonc, plugin.json or .claude-plugin/plugin.json; ignored",
            shown(dir)
        ));
        return None;
    };
    if project && let Some(path) = escaping(dir) {
        warnings.push(format!(
            "{}: resolves outside the plugin directory; plugin ignored",
            shown(&path)
        ));
        return None;
    }
    let here = shown(&manifest);
    let skip = |message: String| format!("{here}: {message}; plugin ignored");
    // fix-T91r: the one door (a project plugin's manifest inside the plugin as opened).
    let parsed = crate::opened::open_judged(project.then_some(dir), &manifest, true)
        .and_then(|(file, _)| crate::opened::read_at_most(&file, u64::MAX))
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .map_err(|e| skip(e.to_string()))
        .and_then(|text| {
            // `here` already names the file; the parse error starts with the absolute path.
            crate::load::parse_jsonc(&text, &manifest).map_err(|e| match e {
                crate::ConfigError::Parse { message, .. } => skip(message),
                other => skip(other.to_string()),
            })
        });
    let mut object = match parsed {
        Ok(Value::Object(object)) => object,
        Ok(_) => {
            warnings.push(skip("the manifest must be an object".to_owned()));
            return None;
        }
        Err(warning) => {
            warnings.push(warning);
            return None;
        }
    };
    let name = match object.get("name") {
        Some(Value::String(name)) if crate::skills::valid_name(name) => name.clone(),
        Some(Value::String(name)) => {
            warnings.push(skip(format!(
                "name `{name}` is not valid (lowercase letters, digits and single hyphens; max 64)"
            )));
            return None;
        }
        _ => {
            warnings.push(skip("field `name` is required".to_owned()));
            return None;
        }
    };
    let version = object
        .get("version")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let claude = manifest.ends_with(".claude-plugin/plugin.json");
    let config = if claude {
        let mut ignored: Vec<String> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| {
                !matches!(
                    n.as_str(),
                    ".claude-plugin" | "agents" | "commands" | "skills"
                ) && (!n.starts_with('.') || n.ends_with(".json"))
            })
            .chain(
                object
                    .keys()
                    .filter(|k| {
                        !matches!(k.as_str(), "name" | "version" | "description" | "author")
                    })
                    .map(|k| format!("plugin.json `{k}`")),
            )
            .collect();
        ignored.sort();
        // A plugin the user disabled is not loaded on purpose; its warning would only be noise.
        let off = disabled.contains(&(name.as_str(), false))
            || (project && disabled.contains(&(name.as_str(), true)));
        if !ignored.is_empty() && !off {
            warnings.push(format!(
                "{}: Claude Code plugin '{name}': only agents, commands and skills are read; not \
                 loaded: {}",
                shown(dir),
                ignored.join(", ")
            ));
        }
        None
    } else {
        match object.get("hae_plugin") {
            None => {}
            Some(v) if v.as_u64().is_some_and(|v| v <= FORMAT_VERSION) => {}
            Some(v) => {
                warnings.push(skip(format!(
                    "hae_plugin {v} is not a format this hae reads ({FORMAT_VERSION})"
                )));
                return None;
            }
        }
        let mut config = match object.remove("config") {
            None => serde_json::Map::new(),
            Some(Value::Object(config)) => config,
            Some(_) => {
                warnings.push(skip("field `config` must be an object".to_owned()));
                return None;
            }
        };
        config.retain(|key, _| {
            let keep = CONFIG_KEYS.contains(&key.as_str());
            if !keep {
                warnings.push(format!(
                    "{here}: plugin '{name}': config key `{key}` is not accepted from a plugin; \
                     ignored"
                ));
            }
            keep
        });
        if let Some(lsp) = config.get_mut("lsp").and_then(Value::as_object_mut) {
            lsp.retain(|key, _| {
                let keep = key == "servers";
                if !keep {
                    warnings.push(format!(
                        "{here}: plugin '{name}': config key `lsp.{key}` is not accepted from a \
                         plugin; ignored"
                    ));
                }
                keep
            });
        }
        let mut config = Value::Object(config);
        if let Err(e) = substitute(&mut config, dir, origin) {
            warnings.push(skip(e.to_string()));
            return None;
        }
        if let Err(crate::ConfigError::Invalid { at, message }) = crate::load::deserialize(&config)
        {
            let message = hae_protocol::text::hide_credentials(&message); // as `load` does (T109-001)
            warnings.push(skip(format!("invalid value at config.{at}: {message}")));
            return None;
        }
        Some(config)
    };
    Some(Plugin {
        info: PluginInfo {
            name,
            version,
            dir: dir.to_path_buf(),
            origin,
            kinds: Vec::new(),
        },
        manifest,
        config,
    })
}

/// The first path among `dir`'s read parts that resolves (through a symlink) outside `dir`.
fn escaping(dir: &Path) -> Option<PathBuf> {
    let real = dir.canonicalize().ok()?;
    let mut stack: Vec<(PathBuf, usize)> = READ_PARTS.iter().map(|p| (dir.join(p), 0)).collect();
    while let Some((path, depth)) = stack.pop() {
        // A missing part or a dangling link is never read.
        let Ok(resolved) = path.canonicalize() else {
            continue;
        };
        if !resolved.starts_with(&real) {
            return Some(path);
        }
        if depth < MAX_DEPTH
            && let Ok(entries) = std::fs::read_dir(&path)
        {
            stack.extend(entries.flatten().map(|e| (e.path(), depth + 1)));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escaping_finds_a_link_out_of_the_plugin_only() {
        let tmp = tempfile::tempdir().unwrap();
        let plugin = tmp.path().join("p");
        std::fs::create_dir_all(plugin.join("skills/a")).unwrap();
        std::fs::write(tmp.path().join("secret"), "x").unwrap();
        std::fs::write(plugin.join("skills/a/SKILL.md"), "x").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("SKILL.md", plugin.join("skills/a/inside.md")).unwrap();
        assert_eq!(escaping(&plugin), None);
        #[cfg(unix)]
        {
            let link = plugin.join("skills/a/notes.md");
            std::os::unix::fs::symlink(tmp.path().join("secret"), &link).unwrap();
            assert_eq!(escaping(&plugin), Some(link));
        }
    }
}
