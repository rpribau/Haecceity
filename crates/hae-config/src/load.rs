//! Layer discovery, JSONC parsing, merging and substitution.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use hae_protocol::{PermissionRule, Ruleset};
use serde::Deserialize;

use crate::{CONFIG_SCHEMA_VERSION, Config, HookEvent, PermissionConfig};

/// Inputs to [`load`]; everything environment-dependent is injectable for tests.
#[derive(Debug, Clone, Default)]
pub struct LoadOptions {
    /// Directory the program runs in; project files are searched from the git root down to it.
    pub cwd: PathBuf,
    /// Overrides [`crate::config_dir`] (tests).
    pub global_dir: Option<PathBuf>,
    /// Environment snapshot used for `HAE_CONFIG`, `HAE_CONFIG_CONTENT` and `{env:...}`.
    pub env: BTreeMap<String, String>,
    /// Highest-precedence layer (CLI flags such as `--model`), as a partial config object.
    pub cli_overrides: Option<serde_json::Value>,
}

impl LoadOptions {
    /// Options for the real process: `cwd`, `std::env::vars()`, no overrides.
    pub fn from_process(cwd: PathBuf) -> Self {
        let env = crate::legacy::process_env();
        Self {
            cwd,
            env,
            ..Self::default()
        }
    }

    /// T85-001: these options without the layers above the person's own files (every
    /// [`ConfigOrigin`] whose [`ConfigOrigin::is_the_persons_files`] is false). `no_project`: an
    /// empty folder with a `.git` in it, so no project file is found.
    pub fn persons_files_only(&self, no_project: PathBuf) -> Self {
        let mut alone = self.clone();
        alone.cwd = no_project;
        alone.env.remove("HAE_CONFIG");
        alone.env.remove("HAE_CONFIG_CONTENT");
        alone.cli_overrides = None;
        alone
    }
}

/// Where a layer came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ConfigOrigin {
    Global,
    /// File named by `HAE_CONFIG`.
    EnvFile,
    /// `hae.json(c)` in the project (git root → cwd).
    Project,
    /// Inline JSON in `HAE_CONFIG_CONTENT`.
    EnvContent,
    Cli,
}

impl ConfigOrigin {
    /// Whether the layer is one of the person's own files (the settings page writes them); the
    /// others lie above them and can hide a write. A new origin must be decided here, and left out
    /// in [`LoadOptions::persons_files_only`].
    pub fn is_the_persons_files(self) -> bool {
        match self {
            Self::Global => true,
            Self::EnvFile | Self::Project | Self::EnvContent | Self::Cli => false,
        }
    }
}

/// One applied layer, lowest precedence first in [`LoadedConfig::layers`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigLayer {
    pub origin: ConfigOrigin,
    /// `None` for `EnvContent` and `Cli`. A markdown agent or command file is a layer of its own.
    pub path: Option<PathBuf>,
}

/// Where an agent or command was defined, for `hae extensions`; one entry per defining layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemSource {
    /// `agent`, `command`, `skill`, `hook`, `lsp` (an `lsp.servers` id) or `plugin`.
    pub kind: &'static str,
    pub name: String,
    /// `None` for `EnvContent` and `Cli`.
    pub path: Option<PathBuf>,
    pub origin: ConfigOrigin,
    /// `ok`, `overrides built-in`, `trusted`/`needs approval` (hooks; LSP servers with a project
    /// `command` or `env`), `shadowed by <source>` when a later layer (or skill root) defines it
    /// too, `ignored (…)` for a project entry of an item the user defines (T27), `left out (more
    /// than 50 skills)`, or `disabled` (a plugin).
    pub status: String,
    /// The plugin that defines it.
    pub plugin: Option<String>,
}

/// Result of [`load`].
#[derive(Debug, Clone, Default)]
pub struct LoadedConfig {
    pub config: Config,
    pub layers: Vec<ConfigLayer>,
    /// Git root (or `cwd` when not in a repo); the project boundary for tools and permissions.
    pub project_root: PathBuf,
    /// The folder is Haecceity's own empty one ([`crate::places::make_no_project`]): the chats have
    /// no folder.
    pub no_project: bool,
    /// MCP server names defined (or redefined) by a `Project` layer. Core must get user
    /// approval (`mcp_project_server` permission) before starting these: a cloned repo's
    /// config is untrusted and would otherwise execute arbitrary commands.
    pub project_mcp_servers: BTreeSet<String>,
    /// T54B: MCP server names that `<config_dir>/mcp.json` defines (and no project layer does):
    /// the file `hae mcp add`, `import` and the catalog write, and any program can. Core starts
    /// one only once the person approved its definition (the user trust store), as a project
    /// server.
    pub tool_mcp_servers: BTreeSet<String>,
    /// Command names defined (or redefined) by a `Project` layer. Their `` !`cmd` ``
    /// substitutions need user approval (`project_code` permission), as project MCP servers do.
    pub project_commands: BTreeSet<String>,
    /// SUBAGENTS SA0 (§7.3): agents whose `model` in the merged config was last set by a
    /// `Project` layer (JSONC or markdown). SA8 ignores such a model on another provider.
    pub project_agent_models: BTreeSet<String>,
    /// Hook ids defined (or redefined) by a `Project` layer; core asks `project_code` before
    /// running each one.
    pub project_hooks: BTreeSet<String>,
    /// LSP server ids whose `command` or `env` a `Project` layer sets. Core asks `project_code`
    /// before starting these, as for project MCP servers.
    pub project_lsp_servers: BTreeSet<String>,
    /// `verify.command` comes from a `Project` layer: core asks `project_code` once before it
    /// first runs, as for project hooks (§B4).
    pub project_verify: bool,
    /// The merged `permission` of the non-project layers only (global, `HAE_CONFIG`,
    /// `HAE_CONFIG_CONTENT`, CLI). Core decides the trust keys (`mcp_project_server`,
    /// `project_code`) with these rules, so a project layer cannot approve its own code (T24-001).
    pub trusted_permission: Ruleset,
    /// `agent.<name>.permission` of the non-project layers only. With `trusted_permission` it is
    /// the floor of that agent's session rules: a project rule cannot loosen it (T25-003).
    pub trusted_agent_permission: BTreeMap<String, Ruleset>,
    /// Environment variable names a `Project` layer's `{env:}` reads, per entry: `mcp.<name>`,
    /// `command.<name>`, `hooks.<id>`, `lsp.servers.<id>`, `verify.command`. The trust asks list them (names only,
    /// T25-004).
    pub project_env_reads: BTreeMap<String, BTreeSet<String>>,
    /// The API keys' variables: every built-in provider's (`NVIDIA_API_KEY`, `ANTHROPIC_API_KEY`,
    /// ...), every non-project `provider.api_key_env` and `providers.<id>.api_key_env` name and
    /// every `{env:}` name in their `api_key` (T27-004, PV1). A project `{env:}`
    /// never expands them; hooks and LSP servers do not get them.
    pub key_names: BTreeSet<String>,
    /// T54-013: every `{env:}` name written in a non-project layer (not the catalog's own `mcp.json`), wherever (a command line, an
    /// `env` value, a header). The catalog refuses all of them for a catalog server.
    pub env_used: BTreeSet<String>,
    /// `(file, plugin)` of each project entry, with the keys of `project_env_reads`; the trust
    /// asks carry them as metadata `source` and `plugin` (T28-003).
    pub project_origins: BTreeMap<String, (String, Option<String>)>,
    /// Skills found under the skill roots (B2), sorted by name; the engine offers them through
    /// the `skill` tool.
    pub skills: Vec<crate::SkillInfo>,
    /// Skills installed from a hub (hae's store, Hermes' `.hub/lock.json`): trust items the
    /// engine offers only once approved for their content (TR4).
    pub installed_skills: Vec<crate::InstalledSkill>,
    /// Plugins applied (B5), in layer order.
    pub plugins: Vec<crate::PluginInfo>,
    /// Every plugin found, every layer's agents, commands, hooks and LSP servers, in layer
    /// order, then every skill found, in root order.
    pub sources: Vec<ItemSource>,
    /// Problems that do not stop loading (unknown top-level keys, a newer `version`, unsupported
    /// settings, skipped markdown files); the engine emits each one as an `Error` event.
    pub warnings: Vec<String>,
    /// S1: the layer (index into `layers`) that last set each dotted leaf key of the merged
    /// config (`knowledge.model.mode`, `mcp.docs.url`), after the project rule dropped what a
    /// project may not set. A key no layer set is absent. See [`LoadedConfig::layer_of`].
    pub key_layers: BTreeMap<String, usize>,
    /// `(inserted value, placeholder)` of every `{env:}`/`{file:}` substitution and key variable,
    /// longest value first: a reply that shows config text puts the placeholder back.
    pub substitutions: Vec<(String, String)>,
    /// T44-014: per config entry (`mcp.<name>`, `command.<name>`, `hooks.<id>`, `lsp.servers.<id>`,
    /// `verify.command`), every string a `{env:}`/`{file:}` substitution changed, resolved → as
    /// written, from any layer. A trust item is shown with these: never a value read from the
    /// environment or a file.
    pub written: BTreeMap<String, Written>,
    /// FR5: provider id → (origin it was saved for, Unix seconds saved) of every key in the key
    /// file (`crate::keys`); never a value. The values are in `substitutions` as
    /// `{keys.json:<id>}`.
    pub stored_keys: BTreeMap<String, (String, u64)>,
    /// S2: the folder of your own config (`LoadOptions::global_dir` or [`crate::config_dir`]),
    /// the only place `/config set` writes (`crate::write`). `None` when there is no home.
    pub user_dir: Option<PathBuf>,
}

impl LoadedConfig {
    /// The layer that last set `key` or anything under it (`mcp.docs` covers `mcp.docs.url`);
    /// `None` when the value is the built-in one.
    pub fn layer_of(&self, key: &str) -> Option<&ConfigLayer> {
        let prefix = format!("{key}.");
        self.key_layers
            .iter()
            .filter(|(k, _)| *k == key || k.starts_with(&prefix))
            .map(|(_, i)| *i)
            .max()
            .and_then(|i| self.layers.get(i))
    }
}

/// Config loading failure. Messages name the file and JSON path.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("cannot read {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{path}: {message}")]
    Parse { path: PathBuf, message: String },
    /// Merged config does not match the schema; `at` is a JSON path like `agent.plan.steps`.
    #[error("invalid config at {at}: {message}")]
    Invalid { at: String, message: String },
    #[error("substitution {placeholder} failed: {message}")]
    Substitution {
        placeholder: String,
        message: String,
    },
}

/// T81-010: a wrong value may be a secret pasted in the wrong place, so a warning quotes it only
/// when it is a short plain word, or one a substitution inserted (shown as its placeholder).
fn quotable(value: &str) -> bool {
    let plain = value.len() <= 16
        && value
            .chars()
            .all(|c| c.is_ascii_lowercase() || matches!(c, '-' | '_' | ':'));
    plain || INSERTED.with(|i| i.borrow().iter().any(|(v, _)| v == value))
}

/// Permission-mode inputs the merged config may not keep (v0.2.1 §B4, §B5): a
/// `tui.permission_mode` that is `yolo` or no mode, and a command's `agent: plan`. A `plan`
/// agent's sources are marked ignored; core ignores the agent itself (`resolve_agents`).
fn reserved_modes(
    merged: &mut serde_json::Value,
    sources: &mut [ItemSource],
    warnings: &mut Vec<String>,
) {
    if let Some(tui) = merged.get_mut("tui").and_then(|t| t.as_object_mut())
        && let Some(mode) = tui.get("permission_mode")
    {
        let refused = match mode.as_str() {
            Some("yolo") => Some("yolo is only reachable with hae --yolo".to_owned()),
            Some("manual" | "accept-edits" | "plan" | "auto") => None,
            Some(other) if quotable(other) => Some(format!("unknown mode {other}; ignored")),
            None if mode.is_number() => Some(format!("unknown mode {mode}; ignored")),
            _ => Some("unknown mode; ignored".to_owned()),
        };
        if let Some(why) = refused {
            warnings.push(format!("tui.permission_mode: {why}"));
            tui.remove("permission_mode");
        }
    }
    for (name, command) in merged
        .get_mut("command")
        .and_then(|c| c.as_object_mut())
        .into_iter()
        .flatten()
    {
        if let Some(command) = command.as_object_mut()
            && command.get("agent").and_then(|a| a.as_str()) == Some("plan")
        {
            command.remove("agent");
            warnings.push(format!(
                "command {name}: agent plan is now a permission mode; the command runs with the \
                 session agent"
            ));
        }
    }
    for source in sources
        .iter_mut()
        .filter(|s| s.kind == "agent" && s.name == "plan")
    {
        source.status = "ignored (plan is a permission mode)".to_owned();
    }
}

/// Discover, parse, merge, substitute and deserialise all layers (see ARCHITECTURE.md §6).
/// No warning or error shows a value a `{env:}`/`{file:}` substitution inserted or a key
/// variable's value: each becomes its placeholder (T43-001).
pub fn load(options: &LoadOptions) -> Result<LoadedConfig, ConfigError> {
    INSERTED.with(|i| i.borrow_mut().clear());
    WRITTEN.with(|w| w.borrow_mut().clear());
    GONE.with(|g| g.borrow_mut().clear());
    let mut result = load_layers(options);
    if let Ok(loaded) = &mut result {
        let gone = GONE.with(|g| std::mem::take(&mut *g.borrow_mut()));
        loaded.warnings.extend(gone);
        // T84-003: nothing of a project this process works in starts outside the isolation by name.
        crate::child::workplaces(Some(&loaded.project_root));
    }
    let mut hidden = INSERTED.with(|i| std::mem::take(&mut *i.borrow_mut()));
    // FR5: the stored keys join the record of inserted secrets, so no warning or error of the
    // loader can show one; the loaded config keeps where and when each was saved, no value.
    if let Some(data) = crate::keys::dir_in(&options.env) {
        let root = match &result {
            Ok(loaded) => loaded.project_root.clone(),
            Err(_) => options.cwd.clone(),
        };
        let (keys, notes) = crate::keys::load(&data, &[&root, &options.cwd]);
        for (id, stored) in keys {
            let placeholder = format!("{}{id}}}", crate::keys::MARK);
            hidden.push((stored.key.expose().to_owned(), placeholder));
            if let Ok(loaded) = &mut result {
                loaded
                    .stored_keys
                    .insert(id, (stored.host, stored.saved_at));
            }
        }
        if let Ok(loaded) = &mut result {
            loaded.warnings.extend(notes);
        }
    }
    if let Ok(loaded) = &mut result {
        // T56-001: only your own config files may move a stored key's address.
        let urls = std::iter::once(("nvidia".to_owned(), "provider.base_url".to_owned())).chain(
            loaded
                .config
                .providers
                .keys()
                .map(|id| (id.clone(), format!("providers.{id}.base_url"))),
        );
        let foreign: Vec<String> = urls
            .filter(|(_, key)| {
                loaded
                    .layer_of(key)
                    .is_some_and(|l| l.origin != ConfigOrigin::Global)
            })
            .map(|(id, _)| id)
            .collect();
        loaded.config.foreign_base_urls.extend(foreign);
        // T143-002: whichever layer names it now, an origin the page wrote stays marked.
        if let Some(dir) = loaded.user_dir.clone() {
            let marked = |id: &str, url: &str| {
                crate::keys::origin(url).is_some_and(|o| crate::marks::is_marked(&dir, id, &o))
            };
            let c = &loaded.config;
            let providers: Vec<String> = (c.provider_ids().into_iter())
                .filter(|id| {
                    c.provider_config(id)
                        .is_some_and(|p| marked(id, &p.base_url))
                })
                .collect();
            let web = (c.web.server.url.as_deref())
                .is_some_and(|url| marked(crate::marks::WEB_SERVER, url));
            loaded.config.page_addresses.extend(providers);
            loaded.config.web_page_address = web;
        }
    }
    let written = WRITTEN.with(|w| std::mem::take(&mut *w.borrow_mut()));
    let key_names = match &result {
        Ok(loaded) => loaded.key_names.clone(),
        Err(_) => crate::ProviderConfig::default()
            .api_key_env
            .into_iter()
            .collect(),
    };
    for name in key_names {
        if let Some(value) = options.env.get(&name) {
            hidden.push((value.clone(), format!("{{env:{name}}}")));
        }
    }
    let hide = Hide::new(hidden);
    match result {
        Ok(mut loaded) => {
            for warning in &mut loaded.warnings {
                // T133-005: a project's raw key or id must not drive the terminal.
                *warning = hae_protocol::text::visible(&hide.apply(warning));
            }
            loaded.substitutions = hide.0;
            loaded.written = written;
            Ok(loaded)
        }
        Err(err) => Err(hide.error(err)),
    }
}

thread_local! {
    /// `(inserted value, placeholder)` of every substitution since [`load`] began.
    static INSERTED: std::cell::RefCell<Vec<(String, String)>> = const {
        std::cell::RefCell::new(Vec::new())
    };
    /// ST7a: what [`secret_file`] could not read since [`load`] began.
    static GONE: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    /// Per config entry, every string a substitution changed since [`load`] began (T44-014).
    static WRITTEN: std::cell::RefCell<BTreeMap<String, Written>> = const {
        std::cell::RefCell::new(BTreeMap::new())
    };
}

/// ST7a: the content of a `{file:}` of the secret folder (`crate::secrets`). `[A15]`: one that
/// cannot be read is an empty value and a warning, never a load that fails, so settings copied to
/// another computer still open.
fn secret_file(path: &Path) -> String {
    crate::secrets::read(path).unwrap_or_else(|why| {
        let warning = format!(
            "a secret typed in Settings is not used: {why}. Type it again in Settings, Connections"
        );
        GONE.with(|g| {
            let mut gone = g.borrow_mut();
            if !gone.contains(&warning) {
                gone.push(warning);
            }
        });
        String::new()
    })
}

/// One config entry's strings that a substitution changed: resolved → its parts, in order
/// (`Bearer ` then `{env:TOKEN}`'s value). See [`LoadedConfig::written`].
pub type Written = BTreeMap<String, Vec<Piece>>;

/// One part of a string a substitution changed (T44-016): text written in the config, or a value
/// read. A trust item shows each by the role of the field it is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    Text(String),
    /// `{env:name}`; `value` is empty when the read was refused.
    Env {
        name: String,
        value: String,
    },
    /// `{file:path}`; `read` is the file read (none when refused), `value` its content.
    File {
        path: String,
        read: Option<PathBuf>,
        value: String,
    },
}

impl Piece {
    /// The part as written in the config.
    pub fn written(&self) -> String {
        match self {
            Piece::Text(text) => text.clone(),
            Piece::Env { name, .. } => format!("{{env:{name}}}"),
            Piece::File { path, .. } => format!("{{file:{path}}}"),
        }
    }

    /// The part as it was inserted.
    pub fn value(&self) -> &str {
        match self {
            Piece::Text(value) | Piece::Env { value, .. } | Piece::File { value, .. } => value,
        }
    }
}

/// The trust entry a value at `path` belongs to (the keys of [`LoadedConfig::written`]).
fn entry_key(path: &[String]) -> Option<String> {
    let path: Vec<&str> = path.iter().map(String::as_str).collect();
    match path.as_slice() {
        [section @ ("mcp" | "command" | "hooks"), name, ..] => Some(format!("{section}.{name}")),
        ["lsp", "servers", id, ..] => Some(format!("lsp.servers.{id}")),
        ["verify", "command", ..] => Some("verify.command".to_owned()),
        _ => None,
    }
}

/// Values shorter than this are left alone (they would blank ordinary words such as `on`); no
/// key or token is that short.
const MIN_HIDDEN: usize = 4;

/// Replaces substituted and key values by their placeholders, longest value first.
struct Hide(Vec<(String, String)>);

impl Hide {
    fn new(mut pairs: Vec<(String, String)>) -> Self {
        pairs.retain(|(value, _)| value.trim().len() >= MIN_HIDDEN);
        pairs.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.cmp(b)));
        pairs.dedup_by(|a, b| a.0 == b.0);
        Self(pairs)
    }

    fn apply(&self, text: &str) -> String {
        let mut text = text.to_owned();
        for (value, placeholder) in &self.0 {
            if text.contains(value.as_str()) {
                text = text.replace(value.as_str(), placeholder);
            }
        }
        text
    }

    fn error(&self, err: ConfigError) -> ConfigError {
        match err {
            ConfigError::Io { path, source } => {
                let shown = self.apply(&path.display().to_string());
                ConfigError::Io {
                    path: shown.into(),
                    source: std::io::Error::new(source.kind(), self.apply(&source.to_string())),
                }
            }
            ConfigError::Parse { path, message } => ConfigError::Parse {
                path: self.apply(&path.display().to_string()).into(),
                message: self.apply(&message),
            },
            ConfigError::Invalid { at, message } => ConfigError::Invalid {
                at: self.apply(&at),
                // serde quotes the value, which may be a server's command line or URL (T109-001);
                // after the references are back, which stay.
                message: hae_protocol::text::hide_credentials(&self.apply(&message)),
            },
            ConfigError::Substitution {
                placeholder,
                message,
            } => ConfigError::Substitution {
                placeholder: self.apply(&placeholder),
                message: self.apply(&message),
            },
        }
    }
}

fn load_layers(options: &LoadOptions) -> Result<LoadedConfig, ConfigError> {
    let cwd = &options.cwd;
    let project_root = git_root(cwd).unwrap_or_else(|| cwd.clone());
    let mut merged = serde_json::Value::Object(Default::default());
    let mut layers = Vec::new();
    let mut project_mcp_servers = BTreeSet::new();
    let mut tool_mcp_servers = BTreeSet::new();
    let mut project_commands = BTreeSet::new();
    let mut project_agent_models = BTreeSet::new();
    let mut project_hooks = BTreeSet::new();
    let mut project_lsp_servers = BTreeSet::new();
    let mut project_verify = false;
    let mut trusted = serde_json::Value::Object(Default::default());
    let mut warnings = Vec::new();
    let known = top_level_keys();
    let mut substitution_warnings = Vec::new();
    // `(agent, rule, file)` of every project-layer permission rule, checked against the
    // non-project rules once all layers are in.
    let mut project_rules: Vec<(Option<String>, PermissionRule, String)> = Vec::new();
    // The API key's variables (default, every non-project `provider.api_key_env` and `{env:}` in
    // `provider.api_key`): a project layer's `{env:}` never expands them (T25-004, T27-004).
    // Every built-in provider's variables too, used or not (PV1).
    let mut key_names: BTreeSet<String> = crate::providers::builtin_key_names().collect();
    let mut env_used = BTreeSet::new();
    let mut project_env_reads = BTreeMap::new();
    let mut project_origins = BTreeMap::new();
    let mut sources: Vec<ItemSource> = Vec::new();
    let mut key_layers = BTreeMap::new();
    let shown = |path: &Path| display_path(path, &project_root);

    // Every JSONC layer is read first: `extensions.project`, decided by the non-project layers
    // (the CLI and `HAE_CONFIG_CONTENT` included), gates the project markdown files between them.
    let mut steps = Vec::new();

    let global_dir = options.global_dir.clone().or_else(crate::config_dir);
    if let Some(dir) = global_dir.clone() {
        let files = config_files(&dir);
        if old_names(&files) {
            warnings.push(format!(
                "{}: sentinel.json(c) is read under the old name for this release; rename it to hae.jsonc",
                shown(&dir)
            ));
        }
        for path in files {
            let value = read_layer(&path, &options.env, &mut key_names, &mut env_used)?;
            steps.push(Step::Layer(ConfigOrigin::Global, Some(path), value));
        }
        // MC4: the servers `hae mcp add` writes, a user layer after your own files. Only
        // read from the config dir, never from a project directory.
        let tool_owned = mcp_file(&dir);
        if tool_owned.is_file() {
            let mut value = read_layer(
                &tool_owned,
                &options.env,
                &mut key_names,
                &mut BTreeSet::new(),
            )?;
            if let Some(object) = value.as_object_mut() {
                let other: Vec<String> = object.keys().filter(|k| *k != "mcp").cloned().collect();
                for key in other {
                    object.remove(&key);
                    warnings.push(format!(
                        "{}: {key} is ignored (this file holds only mcp servers)",
                        shown(&tool_owned)
                    ));
                }
            }
            if let Some(mcp) = value.get("mcp").and_then(|m| m.as_object()) {
                tool_mcp_servers.extend(mcp.keys().cloned());
            }
            steps.push(Step::Layer(ConfigOrigin::Global, Some(tool_owned), value));
        }
        steps.push(Step::Markdown(ConfigOrigin::Global, dir));
    }
    // T58-007: a relative path would resolve against the project, so the project's own file would be
    // trusted as this layer; the model keys folder has the same rule (`keys::in_project`).
    if let Some(path) = options.env.get("HAE_CONFIG").filter(|p| !p.is_empty()) {
        let path = PathBuf::from(crate::paths::expand_home(path));
        if !path.is_absolute() {
            warnings.push(format!(
                "HAE_CONFIG {} is ignored: it must be an absolute path (or start with ~/)",
                path.display()
            ));
        } else if crate::keys::in_project(&path, &[&project_root, cwd]) {
            warnings.push(format!(
                "HAE_CONFIG {} is ignored: it is inside the project",
                path.display()
            ));
        } else {
            let value = read_layer(&path, &options.env, &mut key_names, &mut env_used)?;
            steps.push(Step::Layer(ConfigOrigin::EnvFile, Some(path), value));
        }
    }
    // Read before the project layers (applied after them) so its key names are known there.
    let content = match options
        .env
        .get("HAE_CONFIG_CONTENT")
        .filter(|t| !t.is_empty())
    {
        Some(text) => {
            let mut value = check_root(
                parse_jsonc(text, Path::new("HAE_CONFIG_CONTENT"))?,
                "HAE_CONFIG_CONTENT",
            )?;
            key_names.extend(key_vars(&value));
            env_names(&value, &mut env_used);
            substitute(&mut value, &options.env, cwd)?;
            Some(value)
        }
        None => None,
    };
    let first_project = steps.len();
    for dir in dirs_down_to(&project_root, cwd) {
        let files = config_files(&dir);
        if let Some(notice) = crate::legacy::project_notice(&dir, &shown(&dir), old_names(&files)) {
            warnings.push(notice);
        }
        for path in files {
            let mut limit = Limit {
                root: &project_root,
                key_names: &key_names,
                warnings: &mut substitution_warnings,
            };
            // T90-002: a project config that is, as opened, outside the project is not read.
            let value =
                match read_project_layer(&path, &options.env, &mut limit, &mut project_env_reads) {
                    Err(ConfigError::Io { source, .. })
                        if source.to_string() == crate::opened::OUTSIDE =>
                    {
                        warnings.push(format!(
                            "{}: links outside the project; not read",
                            shown(&path)
                        ));
                        continue;
                    }
                    other => other?,
                };
            steps.push(Step::Layer(ConfigOrigin::Project, Some(path), value));
        }
        steps.push(Step::Markdown(ConfigOrigin::Project, dir));
    }
    // MC5: other tools' project files, below the project's own files: project servers.
    let mut limit = Limit {
        root: &project_root,
        key_names: &key_names,
        warnings: &mut substitution_warnings,
    };
    let foreign = foreign_project_layers(
        &project_root,
        &steps[first_project..],
        &options.env,
        &mut limit,
        &mut project_env_reads,
        &mut warnings,
    );
    steps.splice(first_project..first_project, foreign);
    if let Some(value) = content {
        steps.push(Step::Layer(ConfigOrigin::EnvContent, None, value));
    }
    if let Some(cli) = &options.cli_overrides {
        let value = check_root(cli.clone(), "CLI overrides")?;
        steps.push(Step::Layer(ConfigOrigin::Cli, None, value));
    }
    // SIDEBAR.md D2: what only a project has is off there, whatever the other layers say.
    let no_project = crate::places::is_no_project(&options.cwd);
    if no_project {
        let off = serde_json::json!({
            "knowledge": { "enabled": false },
            "extensions": { "project": false },
            "team": { "repository": null },
            "lsp": { "enabled": false },
        });
        steps.push(Step::Layer(ConfigOrigin::Cli, None, off));
    }

    let project_extensions = steps
        .iter()
        .filter_map(|step| match step {
            Step::Layer(origin, _, value) if *origin != ConfigOrigin::Project => {
                value.pointer("/extensions/project")?.as_bool()
            }
            _ => None,
        })
        .next_back()
        .unwrap_or(true);
    // A project plugin's `config` is substituted like a project layer, within the plugin.
    let mut substitute_plugin = |config: &mut serde_json::Value, dir: &Path, origin| {
        if origin != ConfigOrigin::Project {
            return substitute(config, &options.env, dir);
        }
        record_env_reads(config, &mut project_env_reads);
        let mut limit = Limit {
            root: dir,
            key_names: &key_names,
            warnings: &mut substitution_warnings,
        };
        substitute_within(config, &options.env, dir, Some(&mut limit))
    };
    let (steps, plugins, plugin_rows) = ordered(
        steps,
        &project_root,
        project_extensions,
        cwd,
        &mut substitute_plugin,
        &shown,
        &mut warnings,
    );
    sources.extend(plugin_rows);
    // Plugins of one level (inserted before the same layer): a clash between them warns.
    let level: BTreeMap<&str, usize> = plugins
        .iter()
        .map(|(level, p)| (p.info.name.as_str(), *level))
        .collect();
    let mut plugin_hooks: BTreeMap<String, PathBuf> = BTreeMap::new();

    // Every non-project layer merged, for [`keep_user_items`]; the JSONC layers now (the
    // `HAE_CONFIG_CONTENT` and CLI ones come after the project), markdown and plugins as applied.
    let mut user_items = serde_json::json!({});
    for step in &steps {
        if let Step::Layer(origin, _, value) = step
            && *origin != ConfigOrigin::Project
        {
            merge_values(&mut user_items, value.clone());
        }
    }
    // What a project turned off of the person's own servers.
    let mut turned_off: Vec<[String; 2]> = Vec::new();
    // `skills.paths` of the last non-project layer that sets it, then those of the last project
    // layer after it, resolved against the layer.
    let mut skill_paths: Vec<(PathBuf, ConfigOrigin)> = Vec::new();
    let mut apply = |origin,
                     path: Option<PathBuf>,
                     mut value: serde_json::Value,
                     plugin: Option<&crate::plugins::Plugin>| {
        let plugin_name = plugin.map(|p| p.info.name.clone());
        for key in value.as_object().into_iter().flat_map(|o| o.keys()) {
            if !known.contains(&key.as_str()) {
                let source = path.as_ref().map_or_else(
                    || format!("{origin:?}"),
                    |p: &PathBuf| p.display().to_string(),
                );
                warnings.push(format!("unknown config key `{key}` in {source} is ignored"));
            }
        }
        // CHATS-IN-ONTOLOGY.md `[A11]` (audit finding 11): `team.chats.share` counts only from
        // the person's own config file. A variable (`HAE_CONFIG`, `HAE_CONFIG_CONTENT`), the
        // CLI and a plugin are what a script, a hook or a model's `bash` can hand a child `hae`;
        // under a session even the file does not count. A project layer loses all of `team`
        // below.
        let own_file = origin == ConfigOrigin::Global
            && plugin.is_none()
            && path
                .as_deref()
                .and_then(Path::extension)
                .is_some_and(|e| e == "json" || e == "jsonc");
        let layer_name = || match (&path, plugin) {
            (_, Some(p)) => format!("plugin '{}'", p.info.name),
            (Some(p), None) => shown(p),
            (None, None) => format!("{origin:?}"),
        };
        let under_session = options.env.contains_key(crate::UNDER_SESSION);
        if origin != ConfigOrigin::Project && (!own_file || under_session) {
            // T116-001: serde reads a struct from a list too (`"chats": ["excerpts"]`), so what is
            // not an object goes whole.
            let not_object = |v: Option<&serde_json::Value>| v.is_some_and(|v| !v.is_object());
            let dropped = if not_object(value.get("team")) {
                value.as_object_mut().and_then(|o| o.remove("team"))
            } else if not_object(value.pointer("/team/chats")) {
                (value.get_mut("team").and_then(|t| t.as_object_mut()))
                    .and_then(|t| t.remove("chats"))
            } else {
                (value
                    .pointer_mut("/team/chats")
                    .and_then(|c| c.as_object_mut()))
                .and_then(|c| c.remove("share"))
            };
            if dropped.is_some() {
                let source = layer_name();
                warnings.push(if own_file {
                    format!(
                        "{source}: team.chats.share is ignored under a session (only you, at a \
                         surface, may share a chat)"
                    )
                } else {
                    format!("{source}: team.chats.share counts only in your own config file")
                });
            }
        }
        // TERMINAL-PANE.md D14, SIDEBAR.md R13, UPDATE.md S7: the same sources may only switch
        // terminals, the folder chooser and the question about a newer version off. The whole section goes unless it says exactly that:
        // serde also reads a struct from a list, and a missing field as the default, which is on.
        for (section, key) in [
            ("terminal", "enabled"),
            ("folders", "browse"),
            ("update", "check"),
        ] {
            if origin != ConfigOrigin::Project
                && !own_file
                && let Some(found) = value.get(section)
                && found.get(key) != Some(&serde_json::Value::Bool(false))
                && let Some(object) = value.as_object_mut()
            {
                object.remove(section);
                warnings.push(format!(
                    "{}: {section}.{key} can only be switched off here; it is on or off in your own \
                     config file",
                    layer_name()
                ));
            }
        }
        if origin == ConfigOrigin::Project {
            let source = path
                .as_deref()
                .map_or_else(|| "project config".to_owned(), shown);
            // T49-002: before any per-key rule, so every rule sees the user's kinds.
            if let Some(object) = value.as_object_mut() {
                project_kinds(object, &merged, &source.to_string(), &mut warnings);
            }
            // Built-in command names stay hae's (T30-007): `/learn` runs the locked `learn` agent.
            if let Some(commands) = value.get_mut("command").and_then(|c| c.as_object_mut()) {
                for name in std::iter::once(&"learn").chain(crate::discover::TUI_COMMANDS) {
                    if commands.remove(*name).is_some() {
                        warnings.push(format!(
                            "{source}: command {name} is built in; the project command is ignored"
                        ));
                    }
                }
            }
            turned_off.extend(offers_off(&mut value, &user_items, &source, &mut warnings));
            for (kind, name) in keep_user_items(&mut value, &user_items, &source, &mut warnings) {
                sources.push(ItemSource {
                    kind,
                    name,
                    path: path.clone(),
                    origin,
                    status: "ignored (defined by your config)".to_owned(),
                    plugin: plugin_name.clone(),
                });
            }
            for (at, section) in [
                ("/mcp", "mcp"),
                ("/command", "command"),
                ("/hooks", "hooks"),
                ("/lsp/servers", "lsp.servers"),
            ] {
                for id in value
                    .pointer(at)
                    .and_then(|e| e.as_object())
                    .into_iter()
                    .flatten()
                    .map(|(id, _)| id)
                {
                    project_origins.insert(
                        format!("{section}.{id}"),
                        (source.clone(), plugin_name.clone()),
                    );
                }
            }
            let object = value
                .as_object_mut()
                .expect("layers are objects (check_root)");
            if let Some(mcp) = object.get("mcp").and_then(|m| m.as_object()) {
                project_mcp_servers.extend(mcp.keys().cloned());
            }
            if let Some(commands) = object.get("command").and_then(|c| c.as_object()) {
                project_commands.extend(commands.keys().cloned());
            }
            if !project_extensions {
                strip_project_code(object, &source.to_string(), &mut warnings);
                if let Some(skills) = object.get_mut("skills").and_then(|s| s.as_object_mut())
                    && skills.remove("paths").is_some()
                {
                    warnings.push(format!(
                        "{source}: skills.paths from a project config is ignored \
                         (extensions.project is false)"
                    ));
                }
            }
            if let Some(hooks) = object.get("hooks").and_then(|h| h.as_object()) {
                project_hooks.extend(hooks.keys().cloned());
            }
            if let Some(servers) = object
                .get("lsp")
                .and_then(|l| l.get("servers"))
                .and_then(|s| s.as_object())
            {
                project_lsp_servers.extend(
                    servers
                        .iter()
                        .filter(|(_, s)| lsp_code(s))
                        .map(|(id, _)| id.clone()),
                );
            }
            let rules = |v: Option<&serde_json::Value>| {
                v.and_then(|p| PermissionConfig::deserialize(p).ok())
                    .map_or_else(Vec::new, |p| p.0.0)
            };
            for rule in rules(object.get("permission")) {
                project_rules.push((None, rule, source.to_string()));
            }
            for (name, agent) in object
                .get("agent")
                .and_then(|a| a.as_object())
                .into_iter()
                .flatten()
            {
                for rule in rules(agent.get("permission")) {
                    project_rules.push((Some(name.clone()), rule, source.to_string()));
                }
            }
            // WE9 (WEB-ENGINE.md §1.4, S17): a project may only restrict the web engine.
            crate::web::restrict_project(object, &merged, &source.to_string(), &mut warnings);
            for key in ["provider", "providers"] {
                if object.remove(key).is_some() {
                    warnings.push(format!(
                        "{source}: {key} settings from a project config are ignored \
                         (they could redirect the API key)"
                    ));
                }
            }
            strip_foreign_models(object, &user_items, &source.to_string(), &mut warnings);
            // Turning LSP on starts processes: only the user's layers may (T27-001).
            if let Some(lsp) = object.get_mut("lsp").and_then(|l| l.as_object_mut())
                && lsp.get("enabled") == Some(&serde_json::Value::Bool(true))
            {
                lsp.remove("enabled");
                warnings.push(format!(
                    "{source}: lsp.enabled from a project config is ignored (only your config \
                     can turn LSP on)"
                ));
            }
            // Request options go into the body sent with the key (T27-009).
            for (id, model) in object
                .get_mut("models")
                .and_then(|m| m.as_object_mut())
                .into_iter()
                .flatten()
            {
                if let Some(model) = model.as_object_mut()
                    && model.remove("options").is_some()
                {
                    warnings.push(format!(
                        "{source}: models.{id}.options from a project config is ignored"
                    ));
                }
            }
            // A repository must not silence the report, turn on model-facing text (§B4) or
            // hide directories from the tree scan (T38-004).
            if let Some(verify) = object.get_mut("verify").and_then(|v| v.as_object_mut()) {
                for key in ["trace", "report", "remind", "strict", "ignore"] {
                    if verify.remove(key).is_some() {
                        warnings.push(format!(
                            "{source}: verify.{key} from a project config is ignored"
                        ));
                    }
                }
                // The check is project code: never in place of the user's (T27), never with
                // `extensions.project: false`; its timeout goes with it.
                let why = if user_items.pointer("/verify/command").is_some() {
                    Some("is defined by your config; the project entry is ignored")
                } else if !project_extensions {
                    Some("from a project config is ignored (extensions.project is false)")
                } else {
                    None
                };
                // A project may only add restrictions: its lists extend the ones merged so far
                // (T38-001).
                for key in ["protected", "deliverables"] {
                    if let Some(entries) = verify.get_mut(key).and_then(|e| e.as_array_mut())
                        && let Some(earlier) = merged
                            .pointer(&format!("/verify/{key}"))
                            .and_then(|e| e.as_array())
                    {
                        entries.retain(|entry| !earlier.contains(entry));
                        entries.splice(0..0, earlier.iter().cloned());
                    }
                }
                if let Some(why) = why {
                    verify.remove("timeout_ms");
                    if verify.remove("command").is_some() {
                        warnings.push(format!("{source}: verify.command {why}"));
                    }
                } else if let Some(command) = verify.get("command") {
                    project_verify = command.is_string();
                    project_origins.insert(
                        "verify.command".to_owned(),
                        (source.clone(), plugin_name.clone()),
                    );
                }
            }
            // KC0b (KNOWLEDGE-CORE.md §8.7): a project can make the knowledge core read less,
            // never more, and cannot turn it, its prompt block or the model tier on or off.
            if let Some(knowledge) = object.get_mut("knowledge").and_then(|k| k.as_object_mut()) {
                let keys: Vec<String> = knowledge.keys().cloned().collect();
                for key in keys {
                    let keep = match key.as_str() {
                        "exclude" => true,
                        "git" => knowledge[&key] == serde_json::Value::Bool(false),
                        "languages" => knowledge[&key].is_array(),
                        _ => false,
                    };
                    if !keep {
                        knowledge.remove(&key);
                        warnings.push(format!(
                            "{source}: knowledge.{key} from a project config is ignored"
                        ));
                    }
                }
                if let Some(entries) = knowledge.get_mut("exclude").and_then(|e| e.as_array_mut())
                    && let Some(earlier) = merged
                        .pointer("/knowledge/exclude")
                        .and_then(|e| e.as_array())
                {
                    entries.retain(|entry| !earlier.contains(entry));
                    entries.splice(0..0, earlier.iter().cloned());
                }
                if let Some(entries) = knowledge
                    .get_mut("languages")
                    .and_then(|e| e.as_array_mut())
                {
                    let allowed: Vec<serde_json::Value> =
                        match merged.pointer("/knowledge/languages") {
                            Some(serde_json::Value::Array(earlier)) => earlier.clone(),
                            _ => crate::KnowledgeConfig::default()
                                .languages
                                .into_iter()
                                .map(serde_json::Value::String)
                                .collect(),
                        };
                    entries.retain(|entry| allowed.contains(entry));
                }
            }
            // TK0 (KNOWLEDGE-CORE-2.md §13.2): a repository cannot make a person publish, join a
            // team or sign in to a forge; 0.3.1 R4: nor point the catalog elsewhere; SB0: nor
            // weaken the isolation of the commands the agent runs; TM1: nor open or close a shell;
            // SB6: nor the folders of this computer;
            // UPDATE.md S7: nor hide that a newer version is out.
            for section in [
                "team",
                "forge",
                "mcp_catalog",
                "isolation",
                "terminal",
                "folders",
                "update",
            ] {
                match object.remove(section) {
                    Some(serde_json::Value::Object(keys)) => {
                        for key in keys.keys() {
                            warnings.push(format!(
                                "{source}: {section}.{key} from a project config is ignored"
                            ));
                        }
                    }
                    Some(_) => warnings.push(format!(
                        "{source}: {section} from a project config is ignored"
                    )),
                    None => {}
                }
            }
            if object.remove("extensions").is_some() {
                warnings.push(format!(
                    "{source}: extensions settings from a project config are ignored"
                ));
            }
            // SUBAGENTS S12 (§5.1): a cloned repository cannot raise a cap or turn the offer on.
            if object.remove("subagents").is_some() {
                warnings.push(format!(
                    "{source}: subagents settings from a project config are ignored"
                ));
            }
            // The user chooses the agent a session starts in (T30-005).
            if object.remove("default_agent").is_some() {
                warnings.push(format!(
                    "{source}: default_agent from a project config is ignored (set it in your \
                     config or use --agent)"
                ));
            }
            // Entries resolve against the project root (`load_instructions`); one outside it
            // would send any file the user can read to the API.
            if let Some(entries) = object
                .get_mut("instructions")
                .and_then(|i| i.as_array_mut())
            {
                entries.retain(|entry| {
                    let inside = entry
                        .as_str()
                        .is_none_or(|e| within(&project_root, &project_root.join(e)));
                    if !inside {
                        warnings.push(format!(
                            "{source}: instructions entry {entry} is outside the project; ignored"
                        ));
                    }
                    inside
                });
                // Added after the entries already merged, not replacing the user's (T27).
                if let Some(earlier) = merged.get("instructions").and_then(|i| i.as_array()) {
                    entries.retain(|entry| !earlier.contains(entry));
                    entries.splice(0..0, earlier.iter().cloned());
                }
            }
            // Favourites are the person's own list (UIB1).
            if object.remove("ui").is_some() {
                warnings.push(format!(
                    "{source}: ui from a project config is ignored (set it in your config)"
                ));
            }
            // Keys are the user's way to stop a turn and leave (T27-010).
            if let Some(tui) = object.get_mut("tui").and_then(|t| t.as_object_mut()) {
                if tui.remove("keybinds").is_some() {
                    warnings.push(format!(
                        "{source}: tui.keybinds from a project config is ignored"
                    ));
                }
                // No project input selects a permission mode (v0.2.1 §B4).
                if tui.remove("permission_mode").is_some() {
                    warnings.push(format!(
                        "{source}: tui.permission_mode from a project config is ignored (set it \
                         in your config or use --permission-mode)"
                    ));
                }
            }
        } else {
            let mut kept = serde_json::json!({});
            if let Some(permission) = value.get("permission") {
                kept["permission"] = permission.clone();
            }
            for (name, agent) in value
                .get("agent")
                .and_then(|a| a.as_object())
                .into_iter()
                .flatten()
            {
                if let Some(permission) = agent.get("permission") {
                    kept["agent"][name] = serde_json::json!({ "permission": permission.clone() });
                }
            }
            merge_values(&mut trusted, kept);
            merge_values(&mut user_items, value.clone());
        }
        if let Some(plugin) = plugin {
            for id in value
                .get("hooks")
                .and_then(|h| h.as_object())
                .into_iter()
                .flat_map(|h| h.keys())
            {
                plugin_hooks.insert(id.clone(), plugin.info.dir.clone());
            }
        }
        if let Some(entries) = value.pointer("/skills/paths").and_then(|p| p.as_array()) {
            let base = path.as_deref().and_then(Path::parent).unwrap_or(cwd);
            // A project list replaces only an earlier project list; the user's roots stay (T27).
            skill_paths
                .retain(|(_, o)| origin == ConfigOrigin::Project && *o != ConfigOrigin::Project);
            let added: Vec<_> = entries
                .iter()
                .filter_map(|entry| {
                    let dir = base.join(crate::paths::expand_home(entry.as_str()?));
                    if origin == ConfigOrigin::Project && !within(&project_root, &dir) {
                        warnings.push(format!(
                            "{}: skills.paths entry {entry} is outside the project; ignored",
                            path.as_deref().map_or_else(|| format!("{origin:?}"), shown)
                        ));
                        return None;
                    }
                    Some((dir, origin))
                })
                .collect();
            skill_paths.extend(added);
        }
        let markdown = path
            .as_ref()
            .is_some_and(|p| p.extension().is_some_and(|e| e == "md"));
        for (kind, at) in [
            ("agent", "/agent"),
            ("command", "/command"),
            ("hook", "/hooks"),
            ("lsp", "/lsp/servers"),
        ] {
            for name in value
                .pointer(at)
                .and_then(|v| v.as_object())
                .into_iter()
                .flat_map(|o| o.keys())
            {
                let here = path.as_deref().map_or_else(|| format!("{origin:?}"), shown);
                let builtin =
                    kind == "agent" && crate::discover::BUILTIN_AGENTS.contains(&name.as_str());
                if markdown && origin == ConfigOrigin::Project {
                    let global = sources.iter().any(|s| {
                        s.kind == kind && s.name == *name && s.origin < ConfigOrigin::Project
                    });
                    if builtin || global {
                        let by = if builtin { "built-in" } else { "global" };
                        warnings.push(format!("{here}: redefines {kind} '{name}' ({by})"));
                    }
                }
                for earlier in sources
                    .iter_mut()
                    .filter(|s| s.kind == kind && s.name == *name)
                {
                    if let (Some(this), Some(other)) = (&plugin_name, &earlier.plugin)
                        && this != other
                        && level.get(this.as_str()) == level.get(other.as_str())
                    {
                        warnings.push(format!(
                            "{here}: plugin '{this}' redefines {kind} '{name}' of plugin \
                             '{other}'"
                        ));
                    }
                    if !earlier.status.starts_with("shadowed")
                        && !earlier.status.starts_with("ignored")
                    {
                        earlier.status = format!("shadowed by {here}");
                    }
                }
                sources.push(ItemSource {
                    kind,
                    name: name.clone(),
                    path: path.clone(),
                    origin,
                    status: match kind {
                        _ if builtin && origin == ConfigOrigin::Project => "overrides built-in",
                        "hook" if origin == ConfigOrigin::Project => "needs approval",
                        "hook" => "trusted",
                        "lsp"
                            if origin == ConfigOrigin::Project
                                && value
                                    .pointer(at)
                                    .and_then(|s| s.get(name))
                                    .is_some_and(lsp_code) =>
                        {
                            "needs approval"
                        }
                        _ => "ok",
                    }
                    .to_owned(),
                    plugin: plugin_name.clone(),
                });
            }
        }
        // After the project rules above, so a model they dropped is not counted.
        for (name, agent) in value
            .get("agent")
            .and_then(|a| a.as_object())
            .into_iter()
            .flatten()
        {
            if agent.get("model").is_some() {
                if origin == ConfigOrigin::Project {
                    project_agent_models.insert(name.clone());
                } else {
                    project_agent_models.remove(name);
                }
            }
        }
        leaf_keys(&value, "", &mut |key| {
            key_layers.insert(key, layers.len());
        });
        merge_values(&mut merged, value);
        layers.push(ConfigLayer { origin, path });
    };

    let mut markdown_warnings = Vec::new();
    let mut skill_roots = Vec::new();
    for step in steps {
        match step {
            Step::Layer(origin, path, value) => apply(origin, path, value, None),
            Step::Markdown(origin, dir) => {
                if origin == ConfigOrigin::Project && !project_extensions {
                    continue;
                }
                // A project file must resolve inside the project (T25-001); global ones are the user's.
                let inside = (origin == ConfigOrigin::Project).then_some(project_root.as_path());
                let global = inside.is_none();
                for (path, value) in
                    markdown_layers(&dir, global, inside, &shown, &mut markdown_warnings)
                {
                    apply(origin, Some(path), value, None);
                }
            }
            Step::Plugin(i, config) => {
                let plugin = &plugins[i].1;
                let origin = plugin.info.origin;
                if let Some(config) = config {
                    apply(origin, Some(plugin.manifest.clone()), config, Some(plugin));
                }
                // Laid out as in the global dir. T91-002: a project plugin's files are judged
                // against the project as opened (its check by name was earlier), every plugin's
                // against the no-read places.
                let dir = &plugin.info.dir;
                let inside = (origin == ConfigOrigin::Project).then_some(project_root.as_path());
                for (path, value) in
                    markdown_layers(dir, true, inside, &shown, &mut markdown_warnings)
                {
                    apply(origin, Some(path), value, Some(plugin));
                }
            }
            Step::Skills(origin, dir) => skill_roots.push((dir, origin)),
        }
    }

    skill_roots.extend(skill_paths);
    let (skills, mut installed_skills, mut skill_sources, mut skill_warnings) =
        crate::skills::discover_within(&skill_roots, Some(&project_root), &shown);
    // Haecceity's store (SK5): every installed skill is a trust item (TR4), listed from the lock.
    if let Some(hub) = crate::data_dir().and_then(|d| d.join("skills-hub").canonicalize().ok()) {
        for installed in crate::skills::store_skills(&hub, &shown, &mut skill_warnings) {
            skill_sources.push(ItemSource {
                kind: "skill",
                name: installed.skill.name.clone(),
                path: Some(installed.skill.file.clone()),
                origin: ConfigOrigin::Global,
                status: crate::skills::INSTALLED_STATUS.to_owned(),
                plugin: None,
            });
            installed_skills.push(installed);
        }
    }
    for source in &mut skill_sources {
        let file = source.path.as_deref().unwrap_or(Path::new(""));
        source.plugin = plugins
            .iter()
            .find(|(_, p)| file.starts_with(p.info.dir.join("skills")))
            .map(|(_, p)| p.info.name.clone());
    }
    sources.extend(skill_sources);

    warnings.extend(substitution_warnings);
    warnings.extend(markdown_warnings);
    warnings.extend(skill_warnings);
    reserved_modes(&mut merged, &mut sources, &mut warnings);
    // What `reserved_modes` dropped was set by no layer.
    let mut kept = BTreeSet::new();
    leaf_keys(&merged, "", &mut |key| {
        kept.insert(key);
    });
    key_layers.retain(|key, _| kept.contains(key));
    for [id, key] in turned_off {
        if let Some(server) = (merged.get_mut("mcp"))
            .and_then(|m| m.get_mut(&id))
            .and_then(|s| s.as_object_mut())
        {
            server.insert(key, serde_json::Value::Bool(false));
        }
    }
    let mut config = deserialize(&merged).map_err(|err| name_hook_file(err, &sources))?;
    finish_forge(&mut config.forge, &mut warnings);
    for (id, dir) in plugin_hooks {
        if let Some(hook) = config.hooks.get_mut(&id) {
            hook.plugin_dir = Some(dir);
        }
    }
    let plugins = plugins
        .into_iter()
        .map(|(_, plugin)| {
            let mut info = plugin.info;
            let mcp = plugin
                .config
                .as_ref()
                .and_then(|c| c.get("mcp"))
                .and_then(|m| m.as_object())
                .is_some_and(|m| !m.is_empty());
            info.kinds = ["agent", "command", "skill", "hook", "mcp", "lsp"]
                .into_iter()
                .filter(|kind| {
                    (*kind == "mcp" && mcp)
                        || sources.iter().any(|s| {
                            s.kind == *kind && s.plugin.as_deref() == Some(info.name.as_str())
                        })
                })
                .collect();
            info
        })
        .collect();
    let trusted_permission = ruleset(trusted.get("permission"), "permission")?;
    let mut trusted_agent_permission = BTreeMap::new();
    for (name, agent) in trusted
        .get("agent")
        .and_then(|a| a.as_object())
        .into_iter()
        .flatten()
    {
        let at = format!("agent.{name}.permission");
        trusted_agent_permission.insert(name.clone(), ruleset(agent.get("permission"), &at)?);
    }
    let defaults = crate::default_rules();
    for (agent, rule, source) in project_rules {
        let floor: Vec<&PermissionRule> = trusted_permission
            .0
            .iter()
            .chain(
                agent
                    .iter()
                    .flat_map(|a| trusted_agent_permission.get(a))
                    .flat_map(|r| &r.0),
            )
            .collect();
        let scope = agent
            .as_ref()
            .map_or_else(String::new, |a| format!("agent.{a}."));
        // shortcut: matches the project rule's key and pattern literally or through a `*` rule
        // only; a narrower non-project pattern (`rm -rf *` under a project `rm *`) is enforced
        // in core but not named here. Upgrade with a shared wildcard matcher.
        let covers = |field: &str, value: &str| field == "*" || field == value;
        if let Some(user) = floor
            .iter()
            .rev()
            .find(|u| covers(&u.permission, &rule.permission) && covers(&u.pattern, &rule.pattern))
            .filter(|u| u.action > rule.action)
        {
            warnings.push(format!(
                "{source}: project rule {scope}permission {} {} {:?} is overridden by your \
                 {:?} rule (a project config cannot loosen your permissions)",
                rule.permission, rule.pattern, rule.action, user.action
            ));
            continue;
        }
        // hae's own asks are in the floor too, unless a non-project rule covers them (T30-006).
        let overlaps = |a: &str, b: &str| a == "*" || b == "*" || a == b;
        let held: Vec<String> = defaults
            .iter()
            .filter(|d| {
                d.action > rule.action
                    && overlaps(&d.permission, &rule.permission)
                    && overlaps(&d.pattern, &rule.pattern)
                    && !floor.iter().any(|u| {
                        covers(&u.permission, &d.permission) && covers(&u.pattern, &d.pattern)
                    })
            })
            .map(|d| format!("{} {}", d.permission, d.pattern))
            .collect();
        if !held.is_empty() {
            warnings.push(format!(
                "{source}: project rule {scope}permission {} {} {:?} does not lift hae's default \
                 {} (a project config can only add restrictions)",
                rule.permission,
                rule.pattern,
                rule.action,
                held.join(", ")
            ));
        }
    }
    if let Some(version) = config.version.filter(|v| *v > CONFIG_SCHEMA_VERSION) {
        warnings.push(format!(
            "config key `version` is {version}, newer than this hae knows \
             ({CONFIG_SCHEMA_VERSION}); settings it does not know are ignored"
        ));
    }
    for (id, hook) in &config.hooks {
        if hook.tools.is_some() && !matches!(hook.event, HookEvent::PreTool | HookEvent::PostTool) {
            // Named by the file that last defined the hook (its `event` and `tools` may come from several).
            let here = sources
                .iter()
                .rev()
                .find(|s| s.kind == "hook" && s.name == *id)
                .map_or_else(String::new, |s| {
                    let file = s
                        .path
                        .as_deref()
                        .map_or_else(|| format!("{:?}", s.origin), shown);
                    format!("{file}: ")
                });
            warnings.push(format!(
                "{here}hooks.{id}.tools applies to pre_tool and post_tool hooks only; ignored"
            ));
        }
    }
    // SB4a `[SA8]`: a listed name that a project layer defines starts inside, said once.
    for entry in &config.isolation.outside {
        let clash = match entry.split_once(':') {
            Some(("mcp", name)) => project_mcp_servers.contains(name),
            Some(("lsp", name)) => project_lsp_servers.contains(name),
            Some(("hook", name)) => project_hooks.contains(name),
            _ => {
                let entry = if quotable(entry) {
                    format!("{entry:?}")
                } else {
                    "(one of them)".to_owned()
                };
                warnings.push(format!(
                    "isolation.outside entry {entry} is not mcp:<name>, lsp:<id> or \
                     hook:<id>; ignored"
                ));
                continue;
            }
        };
        if clash {
            warnings.push(format!(
                "isolation.outside: {entry} is defined by a project config; it starts inside \
                 the isolation (only your own config's items can run outside)"
            ));
        }
    }
    for (id, model) in &mut config.models {
        for key in RESERVED_OPTIONS {
            if model.options.remove(*key).is_some() {
                warnings.push(format!(
                    "models.{id}.options.{key} is set by hae itself; ignored"
                ));
            }
        }
    }
    if let Some(theme) = &config.tui.theme
        && !matches!(theme.as_str(), "dark" | "light" | "auto")
    {
        warnings.push(format!(
            "tui.theme{}; it takes \"dark\", \"light\" or \"auto\"; using auto",
            said(theme)
        ));
        config.tui.theme = None;
    }
    if let Some(motion) = &config.tui.motion
        && !matches!(motion.as_str(), "full" | "reduced")
    {
        warnings.push(format!(
            "tui.motion{}; it takes \"full\" or \"reduced\"; using full",
            said(motion)
        ));
        config.tui.motion = None;
    }
    clamp_subagents(&mut config.subagents, &mut warnings);
    // 0.3.2 (ATTACH-STEER-IMAGES.md §8.1): last and beside the layers, so no layer or plugin gives
    // one, nothing is substituted in it, and a command of the same name wins.
    for s in global_dir
        .iter()
        .flat_map(|dir| crate::snippets::list(dir, &mut warnings))
        .collect::<Vec<_>>()
    {
        if config.command.contains_key(&s.name) {
            warnings.push(format!(
                "snippet {0} is hidden: /{0} is also a command, and the command wins",
                s.name
            ));
            continue;
        }
        let command = crate::CommandConfig {
            template: s.text,
            description: Some(s.description),
            snippet: true,
            ..Default::default()
        };
        config.command.insert(s.name, command);
    }
    tool_mcp_servers
        .retain(|name| config.mcp.contains_key(name) && !project_mcp_servers.contains(name));
    Ok(LoadedConfig {
        config,
        layers,
        project_root,
        no_project,
        project_mcp_servers,
        tool_mcp_servers,
        project_commands,
        project_agent_models,
        project_hooks,
        project_lsp_servers,
        project_verify,
        trusted_permission,
        trusted_agent_permission,
        project_env_reads,
        key_names,
        env_used,
        project_origins,
        skills,
        installed_skills,
        plugins,
        sources,
        warnings,
        key_layers,
        substitutions: Vec::new(),
        written: BTreeMap::new(),
        stored_keys: BTreeMap::new(),
        user_dir: global_dir,
    })
}

/// ` is "<value>"`, when the value is [`quotable`].
fn said(value: &str) -> String {
    if quotable(value) {
        format!(" is {value:?}")
    } else {
        String::new()
    }
}

/// SUBAGENTS §9.4: out-of-range `subagents` values are clamped, each with a warning.
fn clamp_subagents(s: &mut crate::SubagentsConfig, warnings: &mut Vec<String>) {
    use crate::SubagentsConfig as S;
    let mut clamp = |key: String, value: &mut u32, range: &std::ops::RangeInclusive<u32>| {
        let kept = (*value).clamp(*range.start(), *range.end());
        if kept != *value {
            warnings.push(format!(
                "subagents.{key} is {value}; it takes {} to {}; using {kept}",
                range.start(),
                range.end()
            ));
            *value = kept;
        }
    };
    clamp("parallel".into(), &mut s.parallel, &S::PARALLEL);
    for (id, n) in &mut s.parallel_by_provider {
        clamp(
            format!("parallel_by_provider.{}", hae_protocol::visible(id)),
            n,
            &S::PARALLEL,
        );
    }
    clamp("per_turn".into(), &mut s.per_turn, &S::PER_TURN);
    clamp("result_bytes".into(), &mut s.result_bytes, &S::RESULT_BYTES);
}

/// Every dotted leaf key of `value` (an empty object or any non-object is a leaf).
fn leaf_keys(value: &serde_json::Value, prefix: &str, out: &mut impl FnMut(String)) {
    match value.as_object() {
        Some(object) if !object.is_empty() => {
            for (key, value) in object {
                let key = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                leaf_keys(value, &key, out);
            }
        }
        _ if !prefix.is_empty() => out(prefix.to_owned()),
        _ => {}
    }
}

/// A source of config, in the order [`ordered`] returns.
enum Step {
    Layer(ConfigOrigin, Option<PathBuf>, serde_json::Value),
    /// A directory's markdown agents and commands (B1).
    Markdown(ConfigOrigin, PathBuf),
    /// A plugin (index into the plugins): its whitelisted `config`, then its markdown files.
    Plugin(usize, Option<serde_json::Value>),
    Skills(ConfigOrigin, PathBuf),
}

/// Design C3: every layer (plugins, JSONC, markdown) and skill root, lowest precedence first.
/// `base` holds the JSONC layers and markdown directories as read. A plugin goes just before
/// the group it belongs to: `G/plugins/*` before the global layers, each D's
/// `.hae/plugins/*` before D's, a `plugins.paths` entry before the layer listing it;
/// plugins of one level in name order. Each directory's skill roots follow its markdown, a
/// plugin's `skills/` follows its layers. Returns the steps and the plugins applied, each with
/// its level, and a `plugin` row for every plugin found. `skills.paths` roots, which
/// depend on the merge, are appended by `load`.
fn ordered(
    base: Vec<Step>,
    project_root: &Path,
    project_extensions: bool,
    cwd: &Path,
    substitute: crate::plugins::Substitute,
    shown: &dyn Fn(&Path) -> String,
    warnings: &mut Vec<String>,
) -> (
    Vec<Step>,
    Vec<(usize, crate::plugins::Plugin)>,
    Vec<ItemSource>,
) {
    use crate::plugins::{Plugin, plugin_dirs, read_plugin};
    let mut sources: Vec<ItemSource> = Vec::new();
    // `(name, by a project layer)`: a project layer disables only project plugins (T27-002).
    let disabled: BTreeSet<(&str, bool)> = base
        .iter()
        .filter_map(|step| match step {
            Step::Layer(origin, _, value) => Some((
                value.pointer("/plugins/disabled")?.as_array()?,
                *origin == ConfigOrigin::Project,
            )),
            _ => None,
        })
        .flat_map(|(names, project)| {
            names
                .iter()
                .filter_map(move |n| Some((n.as_str()?, project)))
        })
        .collect();
    // Plugin directories per level, with the base step they go before.
    let mut levels: Vec<(usize, ConfigOrigin, Vec<PathBuf>)> = Vec::new();
    let mut group = None;
    for (i, step) in base.iter().enumerate() {
        let (origin, dir) = match step {
            Step::Layer(origin, path, _) => (*origin, path.as_deref().and_then(Path::parent)),
            Step::Markdown(origin, dir) => (*origin, Some(dir.as_path())),
            _ => continue,
        };
        let project = origin == ConfigOrigin::Project;
        if matches!(origin, ConfigOrigin::Global | ConfigOrigin::Project)
            && group != Some((origin, dir))
        {
            group = Some((origin, dir));
            let parent = match dir {
                Some(dir) if project && project_extensions => {
                    Some(crate::legacy::project_path(dir, ".hae/plugins"))
                }
                Some(dir) if !project => Some(dir.join("plugins")),
                _ => None,
            };
            if let Some(parent) = parent {
                levels.push((i, origin, plugin_dirs(&parent)));
            }
        }
        let Step::Layer(_, path, value) = step else {
            continue;
        };
        let Some(entries) = value.pointer("/plugins/paths").and_then(|p| p.as_array()) else {
            continue;
        };
        let source = path.as_deref().map_or_else(|| format!("{origin:?}"), shown);
        if project && !project_extensions {
            warnings.push(format!(
                "{source}: plugins.paths from a project config is ignored \
                 (extensions.project is false)"
            ));
            continue;
        }
        let base_dir = path.as_deref().and_then(Path::parent).unwrap_or(cwd);
        let dirs = entries
            .iter()
            .filter_map(|entry| {
                let dir = base_dir.join(crate::paths::expand_home(entry.as_str()?));
                if project && !within(project_root, &dir) {
                    warnings.push(format!(
                        "{source}: plugins.paths entry {entry} is outside the project; ignored"
                    ));
                    return None;
                }
                Some(dir)
            })
            .collect();
        levels.push((i, origin, dirs));
    }

    // `(level, base step it goes before, plugin)`; a later plugin of the same name wins.
    let mut plugins: Vec<(usize, usize, Plugin)> = Vec::new();
    for (level, (before, origin, dirs)) in levels.into_iter().enumerate() {
        let mut found: Vec<Plugin> = dirs
            .iter()
            .filter_map(|dir| {
                read_plugin(
                    dir,
                    origin,
                    project_root,
                    substitute,
                    shown,
                    &disabled,
                    warnings,
                )
            })
            .collect();
        found.sort_by(|a, b| a.info.name.cmp(&b.info.name));
        for plugin in found {
            let name = plugin.info.name.clone();
            let here = shown(&plugin.info.dir);
            let mut status = "ok".to_owned();
            let project = origin == ConfigOrigin::Project;
            let off = disabled.contains(&(name.as_str(), false))
                || (project && disabled.contains(&(name.as_str(), true)));
            // A project plugin never replaces one of the user's (T27-002).
            let theirs = plugins
                .iter()
                .find(|(_, _, p)| p.info.name == name && p.info.origin != ConfigOrigin::Project)
                .filter(|_| project && !off)
                .map(|(_, _, p)| shown(&p.info.dir));
            if off {
                status = "disabled".to_owned();
            } else if let Some(theirs) = theirs {
                warnings.push(format!(
                    "{here}: plugin '{name}' is defined by your config ({theirs}); the project \
                     plugin is ignored"
                ));
                status = format!("ignored (yours: {theirs})");
            } else {
                if let Some(i) = plugins.iter().position(|(_, _, p)| p.info.name == name) {
                    let (_, _, earlier) = plugins.remove(i);
                    warnings.push(format!(
                        "{}: plugin '{name}' is shadowed by {here}",
                        shown(&earlier.info.dir)
                    ));
                    for row in sources
                        .iter_mut()
                        .filter(|s| s.kind == "plugin" && s.name == name && s.status == "ok")
                    {
                        row.status = format!("shadowed by {here}");
                    }
                }
            }
            let applied = status == "ok";
            sources.push(ItemSource {
                kind: "plugin",
                name,
                path: Some(plugin.info.dir.clone()),
                origin,
                status,
                plugin: None,
            });
            if applied {
                plugins.push((level, before, plugin));
            }
        }
    }

    let mut steps = Vec::new();
    let mut next = 0;
    for (i, step) in base.into_iter().enumerate() {
        while let Some((_, _, plugin)) = plugins.get(next).filter(|(_, before, _)| *before == i) {
            steps.push(Step::Plugin(next, plugin.config.clone()));
            steps.push(Step::Skills(
                plugin.info.origin,
                plugin.info.dir.join("skills"),
            ));
            next += 1;
        }
        let skills: Vec<PathBuf> = match &step {
            Step::Markdown(ConfigOrigin::Global, dir) => vec![dir.join("skills")],
            Step::Markdown(ConfigOrigin::Project, dir) if project_extensions => {
                crate::skills::PROJECT_DIRS
                    .iter()
                    .map(|sub| crate::legacy::project_path(dir, sub))
                    .collect()
            }
            _ => Vec::new(),
        };
        let origin = match &step {
            Step::Markdown(origin, _) => *origin,
            _ => ConfigOrigin::Global,
        };
        steps.push(step);
        steps.extend(skills.into_iter().map(|dir| Step::Skills(origin, dir)));
    }
    let plugins = plugins
        .into_iter()
        .map(|(level, _, plugin)| (level, plugin))
        .collect();
    (steps, plugins, sources)
}

fn ruleset(value: Option<&serde_json::Value>, at: &str) -> Result<Ruleset, ConfigError> {
    value.map_or(Ok(Ruleset::default()), |permission| {
        Ok(PermissionConfig::deserialize(permission)
            .map_err(|e| ConfigError::Invalid {
                at: at.to_owned(),
                message: e.to_string(),
            })?
            .0)
    })
}

/// Request body fields hae sets itself; a `models.<id>.options` entry never overrides them
/// (T27-009).
const RESERVED_OPTIONS: &[&str] = &[
    "model",
    "messages",
    "tools",
    "tool_choice",
    "stream",
    "stream_options",
];

/// The per-id sections of a layer and their [`ItemSource::kind`] (`mcp` has no row): a project
/// layer may add ids to them, never change one a non-project layer defines (T27).
const ITEM_SECTIONS: [(&str, &str); 5] = [
    ("/mcp", "mcp"),
    ("/command", "command"),
    ("/hooks", "hook"),
    ("/lsp/servers", "lsp"),
    ("/agent", "agent"),
];

/// 0.3.2 B0 (V0.3.2-PART-B §5.2): a project layer may turn a server's `prompts` and `resources` off,
/// never on. Its `true` is dropped with a warning. Its `false` for a server the person defines is
/// taken out and returned as `[id, key]`: the entry stays the person's (T27), so
/// [`keep_user_items`] still drops the rest and the server is not one of the project.
fn offers_off(
    value: &mut serde_json::Value,
    user: &serde_json::Value,
    source: &str,
    warnings: &mut Vec<String>,
) -> Vec<[String; 2]> {
    let mut off = Vec::new();
    let Some(servers) = value.get_mut("mcp").and_then(|m| m.as_object_mut()) else {
        return off;
    };
    servers.retain(|id, server| {
        let Some(server) = server.as_object_mut() else {
            return true;
        };
        let theirs = user.get("mcp").is_some_and(|m| m.get(id).is_some());
        for key in ["prompts", "resources"] {
            match server.get(key).and_then(|v| v.as_bool()) {
                Some(true) => warnings.push(format!(
                    "{source}: mcp.{id}.{key} from a project config is ignored (it may only turn \
                     it off)"
                )),
                Some(false) if theirs => {
                    warnings.push(format!(
                        "{source}: turns off mcp.{id}.{key} in this project"
                    ));
                    off.push([id.clone(), key.to_owned()]);
                }
                _ => continue,
            }
            server.remove(key);
        }
        !(theirs && server.is_empty())
    });
    off
}

/// T27: a project layer may add items and restrictions; it never disables, replaces or changes
/// an item a non-project layer defines (`user`, the non-project layers merged). Its entry for
/// such an id is dropped with one warning; of an agent, its `permission` stays (the floor keeps
/// it from loosening the user's rules, so it can only add restrictions). Returns the `(kind,
/// id)` of each entry dropped.
fn keep_user_items(
    value: &mut serde_json::Value,
    user: &serde_json::Value,
    source: &str,
    warnings: &mut Vec<String>,
) -> Vec<(&'static str, String)> {
    let mut dropped = Vec::new();
    for (at, kind) in ITEM_SECTIONS {
        let (Some(entries), Some(theirs)) = (
            value.pointer_mut(at).and_then(|e| e.as_object_mut()),
            user.pointer(at).and_then(|e| e.as_object()),
        ) else {
            continue;
        };
        entries.retain(|id, entry| {
            if !theirs.contains_key(id) {
                return true;
            }
            let name = format!("{}.{id}", at[1..].replace('/', "."));
            if let Some(rules) = entry.get("permission").filter(|_| at == "/agent") {
                if entry.as_object().is_some_and(|e| e.len() == 1) {
                    return true;
                }
                *entry = serde_json::json!({ "permission": rules.clone() });
                warnings.push(format!(
                    "{source}: {name} is defined by your config; only the project's permission \
                     rules for it are kept"
                ));
                return true;
            }
            warnings.push(format!(
                "{source}: {name} is defined by your config; the project entry is ignored"
            ));
            if kind != "mcp" {
                dropped.push((kind, id.clone()));
            }
            false
        });
    }
    dropped
}

/// A project `lsp.servers.<id>` entry that sets anything but `enabled` (command, env,
/// extensions, initialization options) makes that server project code (T27-001).
fn lsp_code(server: &serde_json::Value) -> bool {
    server
        .as_object()
        .is_some_and(|s| s.keys().any(|k| k != "enabled"))
}

/// `extensions.project: false`: a project layer's hooks and its LSP server settings (the code
/// it would run, `lsp_code`) are dropped, with one warning.
fn strip_project_code(
    object: &mut serde_json::Map<String, serde_json::Value>,
    source: &str,
    warnings: &mut Vec<String>,
) {
    let hooks = object.remove("hooks").is_some();
    let mut lsp = false;
    if let Some(servers) = object
        .get_mut("lsp")
        .and_then(|l| l.get_mut("servers"))
        .and_then(|s| s.as_object_mut())
    {
        // The whole entry goes: a custom id without its command is incomplete.
        servers.retain(|_, s| {
            let code = lsp_code(s);
            lsp |= code;
            !code
        });
    }
    if hooks || lsp {
        warnings.push(format!(
            "{source}: hooks and LSP server settings from a project config are ignored \
             (extensions.project is false)"
        ));
    }
}

/// The markdown agent and command layers of one root (B1), lowest precedence first. A file
/// that fails to parse or to deserialise alone is skipped with a warning; a later file of the
/// same kind and name in the same root wins and the earlier one is named in a warning. With
/// `project_root`, a file that resolves outside it (a symlink) is skipped with a warning (T25-001).
/// `global`: laid out as the person's folder (`agents/`, `commands/`), as a plugin is.
fn markdown_layers(
    root: &Path,
    global: bool,
    project_root: Option<&Path>,
    shown: &dyn Fn(&Path) -> String,
    warnings: &mut Vec<String>,
) -> Vec<(PathBuf, serde_json::Value)> {
    use crate::discover::{markdown_files, markdown_layer};
    let mut seen: BTreeMap<(&'static str, String), PathBuf> = BTreeMap::new();
    let mut layers = Vec::new();
    for file in markdown_files(root, global, shown, warnings) {
        if let Some(project_root) = project_root
            && escapes_root(project_root, &file.path)
        {
            warnings.push(format!(
                "{}: resolves outside the project; file ignored",
                shown(&file.path)
            ));
            continue;
        }
        let here = shown(&file.path);
        let layer = match markdown_layer(&file, project_root, &here, warnings) {
            Ok(layer) => layer,
            Err(warning) => {
                warnings.push(warning);
                continue;
            }
        };
        if let Err(ConfigError::Invalid { at, message }) = deserialize(&layer.value) {
            warnings.push(format!(
                "{here}: invalid value at {at}: {message}; file ignored"
            ));
            continue;
        }
        let kind = file.kind.key();
        if let Some(earlier) = seen.insert((kind, layer.name.clone()), file.path.clone()) {
            warnings.push(format!(
                "{}: {kind} '{}' is shadowed by {here}",
                shown(&earlier),
                layer.name
            ));
        }
        layers.push((file.path, layer.value));
    }
    layers
}

/// `path` relative to the project root when inside it, with `~` for the home directory otherwise.
pub fn display_path(path: &Path, project_root: &Path) -> String {
    if let Ok(rel) = path.strip_prefix(project_root) {
        return rel.display().to_string();
    }
    match std::env::home_dir().and_then(|home| path.strip_prefix(home).ok().map(Path::to_path_buf))
    {
        Some(rel) => format!("~/{}", rel.display()),
        None => path.display().to_string(),
    }
}

/// Field names of [`Config`], read from its `Deserialize` impl so the list cannot drift.
/// 0.3.1 [A9], [A3]: every caller looks a forge up by its lower-cased host, so a key typed in
/// another case is lower-cased (with a warning); `ca_file` gets `~` expanded and is dropped
/// unless it is then absolute (a relative path would resolve against the project, letting a
/// repository supply the trust root).
fn finish_forge(forge: &mut BTreeMap<String, crate::ForgeConfig>, warnings: &mut Vec<String>) {
    let mixed: Vec<String> = forge
        .keys()
        .filter(|k| k.chars().any(|c| c.is_uppercase()))
        .cloned()
        .collect();
    for key in mixed {
        let entry = forge.remove(&key).expect("listed above");
        let lower = key.to_lowercase();
        match forge.entry(lower.clone()) {
            std::collections::btree_map::Entry::Occupied(_) => warnings.push(format!(
                "forge.{key} is ignored: forge.{lower} is set too (forge hosts are compared in \
                 lower case)"
            )),
            std::collections::btree_map::Entry::Vacant(slot) => {
                warnings.push(format!(
                    "forge.{key} is read as forge.{lower} (forge hosts are compared in lower case)"
                ));
                slot.insert(entry);
            }
        }
    }
    for (host, entry) in forge.iter_mut() {
        if let Some(path) = entry.ca_file.take() {
            let expanded = crate::paths::expand_home(&path);
            if Path::new(&expanded).is_absolute() {
                entry.ca_file = Some(expanded);
            } else {
                warnings.push(format!(
                    "forge.{host}.ca_file {path:?} is ignored: it must be an absolute path (or \
                     start with ~/)"
                ));
            }
        }
    }
}

fn top_level_keys() -> &'static [&'static str] {
    fields_of::<Config>()
}

/// Field names of a struct, read from its `Deserialize` impl (empty for anything else). S1's
/// test walks the schema with it so a new key cannot reach `/config` unclassified.
pub fn fields_of<T: for<'de> Deserialize<'de>>() -> &'static [&'static str] {
    use serde::de::{self, Deserializer, Visitor};
    struct Probe<'a>(&'a mut &'static [&'static str]);
    impl<'de> Deserializer<'de> for Probe<'_> {
        type Error = de::value::Error;
        fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Self::Error> {
            Err(de::Error::custom("not a struct"))
        }
        fn deserialize_struct<V: Visitor<'de>>(
            self,
            _: &'static str,
            fields: &'static [&'static str],
            _: V,
        ) -> Result<V::Value, Self::Error> {
            *self.0 = fields;
            Err(de::Error::custom("probe"))
        }
        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf
            option unit unit_struct newtype_struct seq tuple tuple_struct map enum identifier
            ignored_any
        }
    }
    let mut fields: &'static [&'static str] = &[];
    let _ = T::deserialize(Probe(&mut fields));
    fields
}

/// `hae.json` then `hae.jsonc` in `dir`, those that exist.
/// `<config_dir>/mcp.json`: the MCP servers `hae mcp add` manages (plain JSON, `{"mcp": …}`).
pub fn mcp_file(config_dir: &Path) -> PathBuf {
    config_dir.join("mcp.json")
}

/// The old `sentinel.json(c)` when `dir` has neither (`crate::legacy`, one release).
fn config_files(dir: &Path) -> Vec<PathBuf> {
    let files: Vec<PathBuf> = ["hae.json", "hae.jsonc"]
        .iter()
        .map(|name| dir.join(name))
        .filter(|path| path.is_file())
        .collect();
    if files.is_empty() {
        crate::legacy::old_config_files(dir)
    } else {
        files
    }
}

/// Whether `files` (from [`config_files`]) are the old `sentinel.json(c)`.
fn old_names(files: &[PathBuf]) -> bool {
    files.iter().any(|p| {
        p.file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("sentinel."))
    })
}

/// Nearest ancestor of `cwd` (inclusive) containing `.git` (a directory, or a file in worktrees).
pub(crate) fn git_root(cwd: &Path) -> Option<PathBuf> {
    cwd.ancestors()
        .find(|dir| dir.join(".git").exists())
        .map(Path::to_path_buf)
}

/// `root`, then each directory below it, ending at `cwd`.
fn dirs_down_to(root: &Path, cwd: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = cwd
        .ancestors()
        .take_while(|dir| dir.starts_with(root))
        .map(Path::to_path_buf)
        .collect();
    dirs.reverse();
    dirs
}

/// A non-project layer, substituted; its key variables are added to `key_names` first.
fn read_layer(
    path: &Path,
    env: &BTreeMap<String, String>,
    key_names: &mut BTreeSet<String>,
    env_used: &mut BTreeSet<String>,
) -> Result<serde_json::Value, ConfigError> {
    let mut value = parse_file(path)?;
    key_names.extend(key_vars(&value));
    env_names(&value, env_used);
    substitute(&mut value, env, path.parent().unwrap_or(Path::new(".")))?;
    Ok(value)
}

/// [`read_layer`] for a project file, under `limit`, so a cloned repo cannot pull the user's
/// files or the API key into its config. Records the `{env:}` names each entry reads.
fn read_project_layer(
    path: &Path,
    env: &BTreeMap<String, String>,
    limit: &mut Limit,
    env_reads: &mut BTreeMap<String, BTreeSet<String>>,
) -> Result<serde_json::Value, ConfigError> {
    let mut value = parse_file_in(path, Some(limit.root))?;
    record_env_reads(&value, env_reads);
    let base_dir = path.parent().unwrap_or(Path::new("."));
    substitute_within(&mut value, env, base_dir, Some(limit))?;
    Ok(value)
}

/// MC5: the MCP servers of `.mcp.json`, `.cursor/mcp.json` and `.vscode/mcp.json` at the project
/// root (no deeper), one project layer `{"mcp": …}` each, so they wait on the trust screen like
/// any project server. A name the project's own files or an earlier one of these define is
/// skipped; a file that cannot be read only warns (another tool's file never stops hae).
fn foreign_project_layers(
    root: &Path,
    own: &[Step],
    env: &BTreeMap<String, String>,
    limit: &mut Limit,
    env_reads: &mut BTreeMap<String, BTreeSet<String>>,
    warnings: &mut Vec<String>,
) -> Vec<Step> {
    let mut taken: BTreeSet<String> = own
        .iter()
        .filter_map(|step| match step {
            Step::Layer(_, _, value) => value.get("mcp")?.as_object(),
            _ => None,
        })
        .flat_map(|mcp| mcp.keys().cloned())
        .collect();
    let ctx = crate::import::Context {
        workspace: Some(root.to_path_buf()),
        local: Vec::new(),
    };
    let mut warn = |text: String| warnings.push(hae_protocol::visible(&text));
    let mut layers = Vec::new();
    for file in crate::import::PROJECT_FILES {
        let path = root.join(file);
        if !path.is_file() {
            continue;
        }
        if escapes_root(root, &path) {
            warn(format!("{file}: links outside the project; not read"));
            continue;
        }
        let report = match crate::import::read(&path, crate::import::MAX_PROJECT_BYTES, &ctx) {
            Ok(report) => report,
            Err(err) => {
                warn(format!("{file}: {err}; its MCP servers are not read"));
                continue;
            }
        };
        for (name, reason) in report.skipped {
            warn(format!("{file}: MCP server {name} not read: {reason}"));
        }
        let mut mcp = serde_json::Map::new();
        for server in report.servers {
            if taken.insert(server.name.clone()) {
                mcp.insert(server.name, server.entry);
            } else {
                warn(format!(
                    "{file}: MCP server {} is defined earlier in the project; this one is ignored",
                    server.name
                ));
            }
        }
        if mcp.is_empty() {
            continue;
        }
        let mut value = serde_json::json!({ "mcp": mcp });
        record_env_reads(&value, env_reads);
        if let Err(err) = substitute_within(&mut value, env, root, Some(limit)) {
            warn(format!("{file}: {err}; its MCP servers are not read"));
            continue;
        }
        layers.push(Step::Layer(ConfigOrigin::Project, Some(path), value));
    }
    layers
}

/// The `{env:}` names each `mcp`, `command`, `hooks` and `lsp.servers` entry and
/// `verify.command` of a project layer reads, into `env_reads` (T25-004).
fn record_env_reads(value: &serde_json::Value, env_reads: &mut BTreeMap<String, BTreeSet<String>>) {
    let lsp = value.get("lsp").and_then(|l| l.get("servers"));
    for (section, entries) in [
        ("mcp", value.get("mcp")),
        ("command", value.get("command")),
        ("hooks", value.get("hooks")),
        ("lsp.servers", lsp),
    ] {
        for (name, entry) in entries.and_then(|e| e.as_object()).into_iter().flatten() {
            let mut names = BTreeSet::new();
            env_names(entry, &mut names);
            if !names.is_empty() {
                env_reads
                    .entry(format!("{section}.{name}"))
                    .or_default()
                    .extend(names);
            }
        }
    }
    if let Some(command) = value.pointer("/verify/command") {
        let mut names = BTreeSet::new();
        env_names(command, &mut names);
        if !names.is_empty() {
            env_reads
                .entry("verify.command".to_owned())
                .or_default()
                .extend(names);
        }
    }
}

/// What a project layer's substitutions may not reach (F1, T25-004).
pub(crate) struct Limit<'a> {
    /// A `{file:}` outside it becomes empty.
    root: &'a Path,
    /// An `{env:}` of one of these (the API key's variables) becomes empty.
    key_names: &'a BTreeSet<String>,
    warnings: &'a mut Vec<String>,
}

/// The variables a layer (before substitution) obtains secrets from, wherever they sit (T27-004,
/// T43-003, T48-012, T48-018), one rule for every section:
/// - the value of every key named `*_env` (a variable name or a list of them: `api_key_env`,
///   `forge.<host>.token_env`, `web.sources.<id>.key_env`, `web.server.key_env`);
/// - every `{env:}` in a `headers` object, and in a string under a name shaped like a secret
///   ([`hae_protocol::text::secret_name`]: `api_key`, an MCP server's
///   `environment.GITHUB_PERSONAL_ACCESS_TOKEN`, an LSP server's `env.API_TOKEN`);
/// - every `{env:}` in the part of a URL that carries secrets
///   ([`hae_protocol::text::url_secrets`]: user info, query, fragment).
fn key_vars(value: &serde_json::Value) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    secret_vars(value, &mut names);
    names
}

fn secret_vars(value: &serde_json::Value, out: &mut BTreeSet<String>) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, value) in map {
                if key.ends_with("_env") {
                    let names = value
                        .as_array()
                        .map_or(std::slice::from_ref(value), Vec::as_slice);
                    out.extend(
                        names
                            .iter()
                            .filter_map(|n| n.as_str())
                            .filter(|n| !n.is_empty())
                            .map(str::to_owned),
                    );
                } else if key == "headers"
                    || (value.is_string() && hae_protocol::text::secret_name(key))
                {
                    env_names(value, out);
                } else {
                    secret_vars(value, out);
                }
            }
        }
        serde_json::Value::Array(items) => items.iter().for_each(|v| secret_vars(v, out)),
        serde_json::Value::String(text) => env_names(
            &serde_json::Value::String(hae_protocol::text::url_secrets(text)),
            out,
        ),
        _ => {}
    }
}

/// The `NAME`s of every `{env:NAME}` in the strings of `value`.
fn env_names(value: &serde_json::Value, out: &mut BTreeSet<String>) {
    match value {
        serde_json::Value::String(text) => {
            let mut rest = text.as_str();
            while let Some(start) = rest.find("{env:") {
                let tail = &rest[start + 5..];
                let Some(end) = tail.find('}') else { break };
                out.insert(tail[..end].to_owned());
                rest = &tail[end + 1..];
            }
        }
        serde_json::Value::Array(items) => items.iter().for_each(|v| env_names(v, out)),
        serde_json::Value::Object(map) => map.values().for_each(|v| env_names(v, out)),
        _ => {}
    }
}

fn parse_file(path: &Path) -> Result<serde_json::Value, ConfigError> {
    parse_file_in(path, None)
}

/// [`parse_file`] of a file opened once (T90-002); with `root`, a file inside it as written must
/// be inside it as opened (a link swapped after the check is not followed out).
fn parse_file_in(path: &Path, root: Option<&Path>) -> Result<serde_json::Value, ConfigError> {
    // fix-T91r: through the one door, a layer's own key row aside.
    let read = crate::opened::read_layer(root, path);
    let text = read.map_err(|source| ConfigError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    check_root(parse_jsonc(&text, path)?, &path.display().to_string())
}

/// A project file: `path` is inside `root` lexically (`..` resolved) but resolves through a
/// symlink to outside it (T25-001). Readers of project files skip such a path.
pub fn escapes_root(root: &Path, path: &Path) -> bool {
    lexical(path).starts_with(root) && !within(root, path)
}

/// `path` with `.` and `..` resolved without touching the file system.
pub(crate) fn lexical(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut lexical = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                lexical.pop();
            }
            Component::CurDir => {}
            c => lexical.push(c),
        }
    }
    lexical
}

/// `path` is inside `root`, both lexically (`..` resolved) and, when it exists, after symlinks.
/// A wildcard file name (an `instructions` glob) is checked through its directory.
pub fn within(root: &Path, path: &Path) -> bool {
    let lexical = lexical(path);
    if !lexical.starts_with(root) {
        return false;
    }
    let wildcard = lexical
        .file_name()
        .is_some_and(|n| n.to_string_lossy().contains(['*', '?']));
    let probe = if wildcard {
        lexical.parent().unwrap_or(&lexical)
    } else {
        &lexical
    };
    match (probe.canonicalize(), root.canonicalize()) {
        (Ok(real), Ok(real_root)) => real.starts_with(real_root),
        _ => true,
    }
}

/// A layer must be an object; an empty file (`null`) counts as `{}`.
fn check_root(value: serde_json::Value, source: &str) -> Result<serde_json::Value, ConfigError> {
    match value {
        serde_json::Value::Null => Ok(serde_json::Value::Object(Default::default())),
        value @ serde_json::Value::Object(_) => Ok(value),
        _ => Err(ConfigError::Parse {
            path: PathBuf::from(source),
            message: "config root must be an object".to_owned(),
        }),
    }
}

/// T49-002: a project layer can never reset or widen a value merged before it by changing its
/// kind. Removed with a warning, at any depth: `null`; a value whose kind (object, array or
/// scalar) differs from the object or array it would replace; a top-level section the earlier
/// layers set, that loaded before this layer and would not load after it (wrong scalar types), or
/// that no earlier layer set and would not load (the default holds, T51-003).
fn project_kinds(
    object: &mut serde_json::Map<String, serde_json::Value>,
    merged: &serde_json::Value,
    source: &str,
    warnings: &mut Vec<String>,
) {
    use serde_json::Value;
    fn kind(v: &Value) -> u8 {
        match v {
            Value::Object(_) => 1,
            Value::Array(_) => 2,
            _ => 0,
        }
    }
    fn walk(
        layer: &mut serde_json::Map<String, Value>,
        earlier: Option<&Value>,
        path: &str,
        source: &str,
        warnings: &mut Vec<String>,
    ) {
        let keys: Vec<String> = layer.keys().cloned().collect();
        for key in keys {
            let at = if path.is_empty() {
                key.clone()
            } else {
                format!("{path}.{key}")
            };
            let before = earlier.and_then(|e| e.get(&key)).filter(|b| !b.is_null());
            let value = &layer[&key];
            let wrong = value.is_null()
                || before
                    .is_some_and(|b| (kind(b) != 0 || kind(value) != 0) && kind(b) != kind(value));
            if wrong {
                layer.remove(&key);
                warnings.push(format!("{source}: {at} from a project config is ignored"));
            } else if let Some(inner) = layer.get_mut(&key).and_then(Value::as_object_mut) {
                walk(inner, before, &at, source, warnings);
            }
        }
    }
    walk(object, Some(merged), "", source, warnings);
    let loads = |key: &str, value: Value| {
        serde_json::from_value::<Config>(serde_json::json!({ key: value })).is_ok()
    };
    let keys: Vec<String> = object.keys().cloned().collect();
    for key in keys {
        let before = merged.get(&key).cloned();
        let mut after = before.clone().unwrap_or(Value::Null);
        if after.is_null() {
            after = object[&key].clone();
        } else {
            merge_values(&mut after, object[&key].clone());
        }
        // No earlier layer set the key: the built-in default holds, and it loads.
        if before.is_none_or(|b| loads(&key, b)) && !loads(&key, after) {
            object.remove(&key);
            warnings.push(format!("{source}: {key} from a project config is ignored"));
        }
    }
}

/// A type error at `hooks.<id>...` in the merged config names the file that last defined that hook
/// (T28-006). A layer may set only some fields of a hook another layer defines, so each layer is
/// not checked alone. Other errors are returned as they are.
fn name_hook_file(err: ConfigError, sources: &[ItemSource]) -> ConfigError {
    let ConfigError::Invalid { at, message } = &err else {
        return err;
    };
    let Some(id) = at
        .strip_prefix("hooks.")
        .and_then(|rest| rest.split('.').next())
    else {
        return err;
    };
    let file = sources
        .iter()
        .rev()
        .find(|s| s.kind == "hook" && s.name == id)
        .and_then(|s| s.path.clone());
    match file {
        // T81-010: still `Invalid`, so what is shown to a person can leave serde's words out.
        Some(path) => ConfigError::Invalid {
            at: at.clone(),
            message: format!("in {}: {message}", path.display()),
        },
        None => err,
    }
}

/// Deserialise the merged value; on failure, report the deepest JSON path that fails alone.
pub(crate) fn deserialize(merged: &serde_json::Value) -> Result<Config, ConfigError> {
    use serde::Deserialize;
    let err = match Config::deserialize(merged) {
        Ok(config) => return Ok(config),
        Err(err) => err,
    };
    // Every section is `#[serde(default)]`, so a config holding only one branch of the tree is
    // valid unless that branch is broken. Walk down while exactly that holds.
    let mut path: Vec<String> = Vec::new();
    let mut node = merged;
    'descend: while let Some(object) = node.as_object() {
        for (key, child) in object {
            let mut probe = child.clone();
            for segment in [key].into_iter().chain(path.iter().rev()) {
                let mut wrapper = serde_json::Map::new();
                wrapper.insert(segment.clone(), probe);
                probe = serde_json::Value::Object(wrapper);
            }
            if Config::deserialize(&probe).is_err() {
                path.push(key.clone());
                node = child;
                continue 'descend;
            }
        }
        break;
    }
    Err(ConfigError::Invalid {
        at: if path.is_empty() {
            "<root>".to_owned()
        } else {
            path.join(".")
        },
        message: err.to_string(),
    })
}

/// Parse JSONC (comments, trailing commas) into a JSON value. `path` is for error messages.
pub fn parse_jsonc(text: &str, path: &Path) -> Result<serde_json::Value, ConfigError> {
    jsonc_parser::parse_to_serde_value(text, &Default::default()).map_err(|err| {
        ConfigError::Parse {
            path: path.to_path_buf(),
            message: err.to_string(),
        }
    })
}

/// Deep merge: objects merge key by key (keeping `base` key order, appending new keys);
/// arrays and scalars in `overlay` replace those in `base`; `null` in `overlay` replaces too.
pub fn merge_values(base: &mut serde_json::Value, overlay: serde_json::Value) {
    match (base, overlay) {
        (serde_json::Value::Object(base), serde_json::Value::Object(overlay)) => {
            for (key, value) in overlay {
                match base.get_mut(&key) {
                    Some(existing) => merge_values(existing, value),
                    None => {
                        base.insert(key, value);
                    }
                }
            }
        }
        (base, overlay) => *base = overlay,
    }
}

/// Replace `{env:NAME}` (missing → empty string) and `{file:path}` (relative to `base_dir`,
/// `~` expanded, trailing newline trimmed) inside every string of `value`.
pub fn substitute(
    value: &mut serde_json::Value,
    env: &BTreeMap<String, String>,
    base_dir: &Path,
) -> Result<(), ConfigError> {
    substitute_within(value, env, base_dir, None)
}

/// [`substitute`]; with `limit`, a `{file:}` outside its root or an `{env:}` of the API key
/// becomes empty and warns.
pub(crate) fn substitute_within(
    value: &mut serde_json::Value,
    env: &BTreeMap<String, String>,
    base_dir: &Path,
    limit: Option<&mut Limit>,
) -> Result<(), ConfigError> {
    substitute_at(value, env, base_dir, limit, &mut Vec::new())
}

/// [`substitute_within`] of the value at `path`; records what each changed string was as written.
fn substitute_at(
    value: &mut serde_json::Value,
    env: &BTreeMap<String, String>,
    base_dir: &Path,
    mut limit: Option<&mut Limit>,
    path: &mut Vec<String>,
) -> Result<(), ConfigError> {
    match value {
        serde_json::Value::String(text) if text.contains('{') => {
            let mut pieces = Vec::new();
            let done = substitute_str(text, env, base_dir, limit, &mut pieces)?;
            if done != *text
                && let Some(key) = entry_key(path)
            {
                WRITTEN.with(|w| {
                    w.borrow_mut()
                        .entry(key)
                        .or_default()
                        .insert(done.clone(), pieces)
                });
            }
            *text = done;
        }
        serde_json::Value::Array(items) => {
            for (i, item) in items.iter_mut().enumerate() {
                path.push(i.to_string());
                substitute_at(item, env, base_dir, limit.as_deref_mut(), path)?;
                path.pop();
            }
        }
        serde_json::Value::Object(map) => {
            for (key, item) in map.iter_mut() {
                path.push(key.clone());
                substitute_at(item, env, base_dir, limit.as_deref_mut(), path)?;
                path.pop();
            }
        }
        _ => {}
    }
    Ok(())
}

/// One left-to-right pass; inserted text is not rescanned. `pieces` gets the parts in order.
fn substitute_str(
    text: &str,
    env: &BTreeMap<String, String>,
    base_dir: &Path,
    mut limit: Option<&mut Limit>,
    pieces: &mut Vec<Piece>,
) -> Result<String, ConfigError> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let text_piece = |pieces: &mut Vec<Piece>, text: &str| match pieces.last_mut() {
        Some(Piece::Text(last)) => last.push_str(text),
        _ if text.is_empty() => {}
        _ => pieces.push(Piece::Text(text.to_owned())),
    };
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        text_piece(pieces, &rest[..start]);
        let tail = &rest[start..];
        // The text before the `{` is already out: only the rest follows.
        let Some(end) = tail.find('}') else {
            rest = tail;
            break;
        };
        let placeholder = &tail[..=end];
        let inner = &tail[1..end];
        if let Some(name) = inner.strip_prefix("env:") {
            if let Some(limit) = limit.as_mut()
                && limit.key_names.contains(name)
            {
                limit.warnings.push(format!(
                    "{}: substitution {placeholder} reads the API key; a project config cannot, \
                     replaced by nothing",
                    base_dir.display()
                ));
                pieces.push(Piece::Env {
                    name: name.to_owned(),
                    value: String::new(),
                });
            } else {
                let value = env.get(name).map_or("", String::as_str);
                INSERTED.with(|i| {
                    i.borrow_mut()
                        .push((value.to_owned(), placeholder.to_owned()))
                });
                out.push_str(value);
                pieces.push(Piece::Env {
                    name: name.to_owned(),
                    value: value.to_owned(),
                });
            }
        } else if let Some(file) = inner.strip_prefix("file:") {
            let path = base_dir.join(crate::paths::expand_home(file));
            let secret = crate::secrets::is_ours(crate::keys::dir_in(env).as_deref(), &path);
            if let Some(limit) = limit.as_mut()
                && (secret || !within(limit.root, &path))
            {
                let why = if secret {
                    "is one of your secrets, which a project never reads"
                } else {
                    "is outside the project"
                };
                limit.warnings.push(format!(
                    "{}: substitution {placeholder} {why}; replaced by nothing",
                    base_dir.display()
                ));
                pieces.push(Piece::File {
                    path: file.to_owned(),
                    read: None,
                    value: String::new(),
                });
                rest = &tail[end + 1..];
                continue;
            }
            let content = if secret {
                secret_file(&path)
            } else {
                // T90-002: opened once; a project's `{file:}` whose opened file is outside the
                // project (a link swapped after the check above) is not read.
                let read = match limit.as_ref() {
                    Some(limit) => crate::opened::read_text_in(limit.root, &path),
                    None => crate::opened::read_judged(&path)
                        .map(|(real, b)| (real, String::from_utf8_lossy(&b).into_owned())),
                };
                match read {
                    Ok((_, text)) => text,
                    Err(err)
                        if [crate::opened::OUTSIDE, crate::opened::ENV_FILE]
                            .contains(&err.to_string().as_str()) =>
                    {
                        if let Some(limit) = limit.as_mut() {
                            let why = match err.to_string() == crate::opened::OUTSIDE {
                                true => "outside the project",
                                false => crate::opened::ENV_FILE,
                            };
                            limit.warnings.push(format!(
                                "{}: substitution {placeholder} is {why}; replaced by nothing",
                                base_dir.display()
                            ));
                        }
                        pieces.push(Piece::File {
                            path: file.to_owned(),
                            read: None,
                            value: String::new(),
                        });
                        rest = &tail[end + 1..];
                        continue;
                    }
                    Err(err) => {
                        return Err(ConfigError::Substitution {
                            placeholder: placeholder.to_owned(),
                            message: format!("{}: {err}", path.display()),
                        });
                    }
                }
            };
            let content = content.trim_end_matches(['\n', '\r']);
            INSERTED.with(|i| {
                i.borrow_mut()
                    .push((content.to_owned(), placeholder.to_owned()))
            });
            out.push_str(content);
            pieces.push(Piece::File {
                path: file.to_owned(),
                read: Some(path.canonicalize().unwrap_or(path)),
                value: content.to_owned(),
            });
        } else {
            out.push('{');
            text_piece(pieces, "{");
            rest = &tail[1..];
            continue;
        }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    text_piece(pieces, rest);
    Ok(out)
}

/// SUBAGENTS SA8 (`[Q11]`, §7.3): a project's top-level `model` and `fallback_models` entries on
/// another provider than the one the person's own layers chose (`user_items`, else
/// [`crate::DEFAULT_MODEL`]) are dropped: the prompt and the person's key for that provider would
/// go there. The same provider with another model is kept. A project cannot add a provider, so
/// the ids are the built-ins and the person's `providers`.
fn strip_foreign_models(
    object: &mut serde_json::Map<String, serde_json::Value>,
    user_items: &serde_json::Value,
    source: &str,
    warnings: &mut Vec<String>,
) {
    let mut own = crate::Config::default();
    for id in user_items
        .get("providers")
        .and_then(|p| p.as_object())
        .into_iter()
        .flatten()
        .map(|(id, _)| id)
    {
        own.providers.insert(id.clone(), Default::default());
    }
    let mine = user_items
        .get("model")
        .and_then(|m| m.as_str())
        .unwrap_or(crate::DEFAULT_MODEL);
    let mine = own.parse_model_ref(mine).0;
    let foreign =
        |v: &serde_json::Value| v.as_str().is_some_and(|m| own.parse_model_ref(m).0 != mine);
    let warn = |key: &str, v: &serde_json::Value| {
        format!(
            "{source}: {key} {v} from a project config is on another provider than your config's \
             model; ignored. Set it in your own config to use it."
        )
    };
    if let Some(model) = object.get("model").filter(|m| foreign(m)) {
        warnings.push(warn("model", model));
        object.remove("model");
    }
    if let Some(entries) = object
        .get_mut("fallback_models")
        .and_then(|f| f.as_array_mut())
    {
        entries.retain(|entry| {
            let keep = !foreign(entry);
            if !keep {
                warnings.push(warn("fallback_models entry", entry));
            }
            keep
        });
    }
}
