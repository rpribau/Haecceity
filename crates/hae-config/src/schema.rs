//! Typed configuration. Every struct is `#[serde(default)]` so any layer may be partial.
//! Unknown keys are ignored (forward compatibility); `load` reports unknown top-level keys as
//! warnings.

use std::collections::BTreeMap;
use std::path::PathBuf;

use hae_protocol::{PermissionAction, PermissionMode, PermissionRule, Ruleset, keys};
use serde::{Deserialize, Deserializer};

/// Default model: the only frontier Nemotron 3 model callable on the hosted API at research time.
pub const DEFAULT_MODEL: &str = "nvidia/nemotron-3-ultra-550b-a55b";
/// NVIDIA Cloud OpenAI-compatible endpoint.
pub const DEFAULT_BASE_URL: &str = "https://integrate.api.nvidia.com/v1";
/// Version of this schema, declared by a config as the top-level `version` key. Bump it when a
/// key is renamed or removed or changes meaning; a config declaring a newer version is loaded
/// with a warning, never refused.
pub const CONFIG_SCHEMA_VERSION: u32 = 1;

/// The merged configuration (all layers applied).
#[derive(Debug, Clone, Default, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct Config {
    /// T56-001: provider ids whose `base_url` a non-user layer set (filled by `load`, never read
    /// from a file); `provider_config` copies it into `ProviderConfig::foreign_base_url`.
    #[serde(skip)]
    pub foreign_base_urls: std::collections::BTreeSet<String>,
    /// T143-002: provider ids whose address the settings page wrote (filled by `load`, never read
    /// from a file); `provider_config` copies it into `ProviderConfig::page_address`.
    #[serde(skip)]
    pub page_addresses: std::collections::BTreeSet<String>,
    /// The same for `web.server.url`.
    #[serde(skip)]
    pub web_page_address: bool,
    /// Schema version the file was written for; `None` means [`CONFIG_SCHEMA_VERSION`].
    pub version: Option<u32>,
    /// Main model id; `None` means [`DEFAULT_MODEL`]. Any id the provider serves.
    pub model: Option<String>,
    /// Tried in order when the main model answers 404/410 (unavailable / retired).
    pub fallback_models: Vec<String>,
    /// Settings of the default provider `nvidia` (the form before `providers`; still read). Its
    /// timeouts and `max_retries` are also every other provider's defaults.
    pub provider: ProviderConfig,
    /// Providers by id: entries merge over the built-ins (`crate::BUILTIN_PROVIDERS`) or define new
    /// ones. Model references are `provider/model` (`Config::parse_model_ref`). Never read from
    /// a project layer.
    pub providers: BTreeMap<String, ProviderEntry>,
    /// Per-model overrides keyed by model id.
    pub models: BTreeMap<String, ModelOverride>,
    /// Primary agent used at startup; `None` means `build`.
    pub default_agent: Option<String>,
    /// Agent definitions; keys override/extend the built-ins (`build`, `learn`); `plan` is
    /// reserved (a permission mode) and ignored.
    pub agent: BTreeMap<String, AgentConfig>,
    /// Custom slash commands keyed by name.
    pub command: BTreeMap<String, CommandConfig>,
    /// MCP servers keyed by name (name becomes the tool prefix).
    pub mcp: BTreeMap<String, McpServerConfig>,
    /// Global permission rules, applied after agent defaults.
    pub permission: PermissionConfig,
    /// Extra instruction files (paths or globs, relative to the defining file) appended to the
    /// system prompt alongside `AGENTS.md`.
    pub instructions: Vec<String>,
    pub compaction: CompactionConfig,
    pub tool_output: ToolOutputConfig,
    pub tui: TuiConfig,
    /// Preferences every front end shares (the web page and the TUI). Never read from a project
    /// layer.
    pub ui: UiConfig,
    pub learn: LearnConfig,
    pub extensions: ExtensionsConfig,
    pub skills: SkillsConfig,
    pub plugins: PluginsConfig,
    pub lsp: LspConfig,
    /// User commands run on engine events, keyed by id (run in id order).
    pub hooks: BTreeMap<String, HookConfig>,
    pub verify: VerifyConfig,
    pub knowledge: KnowledgeConfig,
    /// The team knowledge core (docs/design/KNOWLEDGE-CORE-2.md §5, §13.2). Never read from a
    /// project layer.
    pub team: TeamConfig,
    /// Forges by host (`github.com`, a self-hosted host): kind and sign-in settings (§9). Never
    /// read from a project layer.
    pub forge: BTreeMap<String, ForgeConfig>,
    /// The web engine (docs/design/WEB-ENGINE.md §1.4); a project layer may only restrict it.
    pub web: crate::web::WebConfig,
    /// Adding MCP servers from the registry's catalog (0.3.1 §4). Top-level, not under `mcp`,
    /// because every key of `mcp` is a server name. Never read from a project layer.
    pub mcp_catalog: McpCatalogConfig,
    /// The isolation of the commands the agent runs (docs/design/SANDBOX-CHILDREN.md §4.5). Read
    /// from the person's layers only: a project layer's is dropped with a warning.
    pub isolation: IsolationConfig,
    /// Subagents (docs/design/SUBAGENTS.md §9.4). Read from the person's layers only: a project
    /// layer's is dropped with a warning (§5.1).
    pub subagents: SubagentsConfig,
    /// Terminals in the web page (docs/design/TERMINAL-PANE.md §10.4). Never read from a project
    /// layer or a plugin; only the person's own file can turn them on.
    pub terminal: TerminalConfig,
    /// The folder chooser of a page in a browser (docs/design/SIDEBAR.md §6.3). Never read from a
    /// project layer or a plugin; only the person's own file can turn it on.
    pub folders: FoldersConfig,
    /// The question about a newer version (docs/design/UPDATE.md §7.2). Never read from a project
    /// layer or a plugin; only the person's own file can turn it on.
    pub update: UpdateConfig,
}

/// `update`: whether Haecceity asks once a day whether a newer version is out.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct UpdateConfig {
    pub check: bool,
}

impl Default for UpdateConfig {
    fn default() -> Self {
        Self { check: true }
    }
}

/// `terminal`: whether a paired page may open a shell of the person's account.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct TerminalConfig {
    pub enabled: bool,
}

impl Default for TerminalConfig {
    fn default() -> Self {
        Self { enabled: true }
    }
}

/// `folders`: whether a paired page may walk the folders of this computer and open any as a project.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct FoldersConfig {
    pub browse: bool,
}

impl Default for FoldersConfig {
    fn default() -> Self {
        Self { browse: true }
    }
}

/// `subagents` (SUBAGENTS SA0): what the harness decides about children. `load` clamps
/// out-of-range values with a warning.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct SubagentsConfig {
    /// Whether the built-in `explore` is offered to the model (`[Q2]`).
    pub explore: Offer,
    /// Read-only children at once on a provider not in `parallel_by_provider` (1 to 8).
    pub parallel: u32,
    /// Read-only children at once per provider id; a user layer merges over the default.
    #[serde(deserialize_with = "over_one_at_a_time")]
    pub parallel_by_provider: BTreeMap<String, u32>,
    /// The batch form of `task` (`tasks: [...]`).
    pub batch: bool,
    /// Children one turn may start (1 to 32).
    pub per_turn: u32,
    /// Tokens all children of one turn may use; 0 = no limit (`[Q8]`).
    pub tokens_per_turn: u64,
    /// Wall time per child in seconds; 0 = no limit.
    pub seconds: u64,
    /// Bytes of a child's report kept in the result (1,024 to 51,200).
    pub result_bytes: u32,
}

impl SubagentsConfig {
    /// `[Q4]`, `[Q9]`: one child at a time on NVIDIA (its request limit) and on the local
    /// servers (they usually answer one request at a time).
    pub const ONE_AT_A_TIME: [&'static str; 5] =
        ["nvidia", "ollama", "lmstudio", "llamacpp", "vllm"];
    pub const PARALLEL: std::ops::RangeInclusive<u32> = 1..=8;
    pub const PER_TURN: std::ops::RangeInclusive<u32> = 1..=32;
    pub const RESULT_BYTES: std::ops::RangeInclusive<u32> = 1_024..=51_200;
}

impl Default for SubagentsConfig {
    fn default() -> Self {
        Self {
            explore: Offer::Auto,
            parallel: 3,
            parallel_by_provider: Self::ONE_AT_A_TIME
                .iter()
                .map(|id| ((*id).to_owned(), 1))
                .collect(),
            batch: false,
            per_turn: 8,
            tokens_per_turn: 200_000,
            seconds: 600,
            result_bytes: 8_192,
        }
    }
}

/// `parallel_by_provider` as written, over [`SubagentsConfig::ONE_AT_A_TIME`]'s entries.
fn over_one_at_a_time<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<String, u32>, D::Error> {
    let mut map = SubagentsConfig::default().parallel_by_provider;
    map.extend(BTreeMap::<String, u32>::deserialize(d)?);
    Ok(map)
}

/// `"auto"` (decided by the model's profile), `"on"` or `"off"`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Offer {
    #[default]
    Auto,
    On,
    Off,
}

/// `isolation` (SB0): on by default wherever the system offers it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct IsolationConfig {
    /// `"on"` (the default) or `"off"`: the policy for every child the engine starts.
    pub children: OnOff,
    /// Items that start with no policy (`mcp:<name>`, `lsp:<name>`, `hook:<id>`); SB4a reads it.
    pub outside: Vec<String>,
}

impl IsolationConfig {
    /// The prefixes of [`IsolationConfig::outside`]'s entries.
    pub const KINDS: [&'static str; 3] = ["mcp", "lsp", "hook"];

    /// SB4a: the items of `kind` among `names` that start with no policy: listed as
    /// `<kind>:<name>` and not defined by a project layer (`project`). `[SA8]`: a project cannot
    /// borrow a name from the person's list; its item of that name starts inside.
    pub fn outside_of<'a>(
        &self,
        kind: &str,
        names: impl IntoIterator<Item = &'a String>,
        project: &std::collections::BTreeSet<String>,
    ) -> Vec<String> {
        names
            .into_iter()
            .filter(|name| {
                !project.contains(*name)
                    && (self.outside.iter())
                        .any(|entry| entry.split_once(':') == Some((kind, name.as_str())))
            })
            .cloned()
            .collect()
    }
}

/// `"on"` or `"off"`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum OnOff {
    #[default]
    On,
    Off,
}

/// `mcp_catalog`: the web UI's "Add a server" (docs/design/V0.3.1.md §4).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct McpCatalogConfig {
    /// `false` hides the catalog and refuses its verbs (`disabled`).
    pub enabled: bool,
    /// The registry's base URL; `None`: the official registry.
    pub url: Option<String>,
}

impl Default for McpCatalogConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            url: None,
        }
    }
}

/// The API a provider speaks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Dialect {
    /// OpenAI chat completions (`POST {base_url}/chat/completions`).
    #[default]
    OpenaiChat,
    /// Anthropic Messages (`POST {base_url}/messages`, `x-api-key`).
    AnthropicMessages,
    /// The official Claude Code CLI on the user's Claude subscription (CS1, a port of the
    /// hermes-agent plugin `claude-subscription-directsdk`): no key, no base URL.
    ClaudeCode,
}

/// Connection settings of one provider, resolved (`Config::provider_config`). As the
/// top-level `provider` key: the default provider `nvidia`'s settings.
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct ProviderConfig {
    pub dialect: Dialect,
    /// Default [`DEFAULT_BASE_URL`]; point at a self-hosted NIM to use one.
    pub base_url: String,
    /// Literal key (normally `"{env:NAME}"`); wins over `api_key_env` when set.
    pub api_key: Option<String>,
    /// Environment variable names tried in order for the API key. Default `["NVIDIA_API_KEY"]`;
    /// e.g. `["NVIDIA_API_KEY", "key"]` for a `.env` that names the variable `key`.
    pub api_key_env: Vec<String>,
    /// Optional dotenv file (relative to the project root) consulted for `api_key_env` names
    /// that are not in the process environment. Never loaded unless set.
    pub env_file: Option<PathBuf>,
    /// Extra HTTP headers on every request.
    pub headers: BTreeMap<String, String>,
    pub connect_timeout_ms: u64,
    /// Wait this long for the response headers of a request (slow queues answer after minutes).
    pub first_byte_timeout_ms: u64,
    /// Abort a stream that delivers no chunk for this long.
    pub stream_idle_timeout_ms: u64,
    /// Max retries of a failed model request: 5xx, timeouts and transport errors (also a stream
    /// cut mid-answer). Rate limits (429) do not count: they are waited out separately.
    pub max_retries: u32,
    /// Client-side request limit (the trial tier has an undocumented RPM limit); `None` = off.
    pub requests_per_minute: Option<u32>,
    /// Dialect-specific settings, read by that dialect only (`claude_code`: `claude_config_dir`,
    /// `max_concurrent`, `extra_usage`, … see docs/PROVIDERS.md).
    pub settings: serde_json::Map<String, serde_json::Value>,
    /// T56-001: `base_url` was set by a layer a child process or an environment variable can
    /// supply (`HAE_CONFIG`, `HAE_CONFIG_CONTENT`, `--config`): a stored key is never sent there.
    /// Only your own config files (and the built-in address) may point a stored key somewhere.
    #[serde(skip)]
    pub foreign_base_url: bool,
    /// T143-002: the settings page wrote `base_url`: a key from the environment (or `env_file`) is
    /// never sent there, only a key saved for that origin.
    #[serde(skip)]
    pub page_address: bool,
    /// A provider of your own that names no variable (`api_key_env` absent, not `[]`): the key
    /// saved for it in the key file is sent when there is one, else no key.
    #[serde(skip)]
    pub optional_key: bool,
}

impl ProviderConfig {
    /// Whether a key may be set for this provider (a variable, a dotenv file or a saved one).
    pub fn takes_key(&self) -> bool {
        !self.api_key_env.is_empty() || self.env_file.is_some() || self.optional_key
    }
}

impl Default for ProviderConfig {
    fn default() -> Self {
        Self {
            dialect: Dialect::OpenaiChat,
            base_url: DEFAULT_BASE_URL.to_owned(),
            api_key: None,
            api_key_env: vec!["NVIDIA_API_KEY".to_owned()],
            env_file: None,
            headers: BTreeMap::new(),
            connect_timeout_ms: 10_000,
            first_byte_timeout_ms: 300_000,
            stream_idle_timeout_ms: 120_000,
            max_retries: 5,
            requests_per_minute: Some(30),
            settings: serde_json::Map::new(),
            foreign_base_url: false,
            page_address: false,
            optional_key: false,
        }
    }
}

/// One `providers.<id>` entry; every key optional, merged over the built-in or default values.
/// No `env_file`: a key comes from the environment or a literal in your own config.
#[derive(Debug, Clone, Default, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct ProviderEntry {
    pub dialect: Option<Dialect>,
    pub base_url: Option<String>,
    /// Literal key (normally `"{env:NAME}"`); wins over `api_key_env`.
    pub api_key: Option<String>,
    /// Environment variable names tried in order; `[]` means the provider needs no key. Absent on
    /// a provider of your own: the key saved for it, if one is.
    pub api_key_env: Option<Vec<String>>,
    pub headers: Option<BTreeMap<String, String>>,
    pub connect_timeout_ms: Option<u64>,
    pub first_byte_timeout_ms: Option<u64>,
    pub stream_idle_timeout_ms: Option<u64>,
    /// `0` turns the client-side limit off.
    pub requests_per_minute: Option<u32>,
    /// Dialect-specific settings (`ProviderConfig::settings`).
    pub settings: Option<serde_json::Map<String, serde_json::Value>>,
}

/// Per-model settings; `None` fields fall back to the built-in model table in `hae-provider`.
#[derive(Debug, Clone, Default, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct ModelOverride {
    pub context_window: Option<u64>,
    /// `max_tokens` per request (includes reasoning tokens).
    pub max_output_tokens: Option<u32>,
    pub temperature: Option<f32>,
    pub top_p: Option<f32>,
    pub top_k: Option<u32>,
    /// `chat_template_kwargs.enable_thinking` default for this model.
    pub enable_thinking: Option<bool>,
    /// Top-level `reasoning_budget` (honoured by Super-VL / Omni).
    pub reasoning_budget: Option<u32>,
    pub parallel_tool_calls: Option<bool>,
    /// Send `reasoning_content` back in history (default false).
    pub preserve_reasoning_in_history: Option<bool>,
    /// Extra top-level request body fields, passed through verbatim.
    pub options: serde_json::Map<String, serde_json::Value>,
    /// Text added to the system prompt after the base (or agent) prompt, for this model only.
    pub prompt_addendum: Option<String>,
    /// How thinking is sent (PV3): `none`, `nemotron`, `toggle` (`enable_thinking`), `effort`
    /// (`reasoning_effort`), `openrouter` (`reasoning.effort`), `anthropic`. Unknown words are
    /// ignored.
    pub reasoning: Option<String>,
    /// The model writes its reasoning inside `<think>…</think>` in the text.
    pub think_tags: Option<bool>,
    /// 0.3.2: the model reads pictures (`true`: they are sent to it; `false`: it gets their
    /// names). `None`: what the model data says, and no when it says nothing.
    pub images: Option<bool>,
}

/// Where an agent can be selected.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentMode {
    /// Selectable as the main agent (Tab cycles).
    Primary,
    /// Only invokable by other agents (deferred with the `task` tool).
    Subagent,
    #[default]
    All,
}

/// An agent definition (JSON `agent.<name>`). Unset fields inherit from the built-in agent of
/// the same name, then from global settings.
#[derive(Debug, Clone, Default, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct AgentConfig {
    pub description: Option<String>,
    pub mode: AgentMode,
    pub model: Option<String>,
    /// System prompt body; `{file:path}` substitution applies.
    pub prompt: Option<String>,
    pub temperature: Option<f32>,
    pub top_p: Option<f32>,
    /// Max loop steps per turn; `None` = unlimited.
    pub steps: Option<u32>,
    pub enable_thinking: Option<bool>,
    pub parallel_tool_calls: Option<bool>,
    /// Agent rules, applied after the built-in defaults and the global `permission`.
    pub permission: PermissionConfig,
    pub hidden: bool,
    pub disable: bool,
    /// SUBAGENTS SA0 (§2.4): `false` leaves `AGENTS.md`, `learned.md`, the `instructions` files
    /// and the MCP servers' instructions out of this agent's system prompt. `None` is the
    /// built-in agent's value, else `true`.
    pub instructions: Option<bool>,
}

/// A custom slash command (JSON `command.<name>`).
#[derive(Debug, Clone, Default, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct CommandConfig {
    /// Prompt template: `$ARGUMENTS`, `$1`..`$9`, `` !`shell` `` and `@path` are expanded.
    pub template: String,
    pub description: Option<String>,
    /// Run with this agent instead of the current one.
    pub agent: Option<String>,
    pub model: Option<String>,
    /// 0.3.2: a prompt snippet of the person (`snippets/<name>.md`): text only, its `` !`shell` ``
    /// stays text. Set by the loader, no config key (`[A8]` of ATTACH-STEER-IMAGES.md).
    #[serde(skip)]
    pub snippet: bool,
}

/// MCP server definition (JSON `mcp.<name>`), discriminated by `type`.
#[derive(Debug, Clone, PartialEq, Deserialize, serde::Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum McpServerConfig {
    /// Spawned child process speaking MCP over stdio.
    Local {
        /// Program and arguments, e.g. `["npx", "-y", "pkg"]`.
        command: Vec<String>,
        #[serde(default)]
        cwd: Option<PathBuf>,
        #[serde(default)]
        environment: BTreeMap<String, String>,
        #[serde(default = "default_true")]
        enabled: bool,
        /// Deprecated: used for startup and tool calls when `startup_timeout_ms` or
        /// `tool_timeout_ms` is not set.
        #[serde(default)]
        timeout_ms: Option<u64>,
        #[serde(flatten)]
        options: McpServerOptions,
    },
    /// Streamable-HTTP server.
    Remote {
        url: String,
        #[serde(default)]
        headers: BTreeMap<String, String>,
        #[serde(default = "default_true")]
        enabled: bool,
        /// Deprecated, as for `local`.
        #[serde(default)]
        timeout_ms: Option<u64>,
        #[serde(flatten)]
        options: McpServerOptions,
    },
}

/// Keys every MCP server takes (MC1+MC2, RS4 §5.7).
#[derive(Debug, Clone, PartialEq, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct McpServerOptions {
    /// Connect and first `tools/list`; default 15 s (or `timeout_ms`).
    pub startup_timeout_ms: Option<u64>,
    /// Each tool call and each later `tools/list`; default 120 s (or `timeout_ms`).
    pub tool_timeout_ms: Option<u64>,
    /// Cap on one tool result, below the global `tool_output.max_bytes` (never above it);
    /// counted in bytes like that limit. The full result goes to the spill file.
    pub max_output_chars: Option<usize>,
    /// A failed start ends the first turn with the reason. Ignored for a server a project
    /// config defines (a repository cannot stop your session).
    pub required: bool,
    /// Only tools whose name matches one of these globs (`*`, `?`); empty = all.
    pub include: Vec<String>,
    /// Tools whose name matches one of these globs are hidden (after `include`).
    pub exclude: Vec<String>,
    /// Offer its prompts as `/server:prompt` (0.3.2); a project layer may only turn it off.
    pub prompts: bool,
    /// Offer its resources in the `@` list and to the agent (0.3.2); as `prompts`.
    pub resources: bool,
    /// OAuth sign-in settings of a remote server (MC6); all optional.
    pub oauth: McpOAuthConfig,
}

impl Default for McpServerOptions {
    fn default() -> Self {
        Self {
            startup_timeout_ms: None,
            tool_timeout_ms: None,
            max_output_chars: None,
            required: false,
            include: Vec::new(),
            exclude: Vec::new(),
            prompts: true,
            resources: true,
            oauth: McpOAuthConfig::default(),
        }
    }
}

/// `mcp.<name>.oauth` (MC6): how `hae mcp login` registers and what it asks for. Without
/// any of them hae registers dynamically when the authorization server allows it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct McpOAuthConfig {
    /// A client registered by you with the authorization server (used when it does not take
    /// client metadata documents).
    pub client_id: Option<String>,
    /// An HTTPS URL of a client metadata document you host (CIMD), tried first.
    pub client_metadata_url: Option<String>,
    /// A fixed loopback port for the redirect (`http://127.0.0.1:<port>/callback`), for a
    /// client registered with that exact redirect; default: a random free port.
    pub callback_port: Option<u16>,
    /// Scopes to ask for, space separated; default: what the server advertises.
    pub scope: Option<String>,
}

impl McpServerConfig {
    pub fn enabled(&self) -> bool {
        match self {
            Self::Local { enabled, .. } | Self::Remote { enabled, .. } => *enabled,
        }
    }

    /// The deprecated single timeout.
    pub fn timeout_ms(&self) -> Option<u64> {
        match self {
            Self::Local { timeout_ms, .. } | Self::Remote { timeout_ms, .. } => *timeout_ms,
        }
    }

    /// MC3: the per-project on/off state overrides the config's `enabled`.
    pub fn set_enabled(&mut self, on: bool) {
        match self {
            Self::Local { enabled, .. } | Self::Remote { enabled, .. } => *enabled = on,
        }
    }

    pub fn options(&self) -> &McpServerOptions {
        match self {
            Self::Local { options, .. } | Self::Remote { options, .. } => options,
        }
    }
}

/// When a hook runs (docs/design/V0.1-EXTENSIONS.md §B4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HookEvent {
    SessionStart,
    PreTool,
    PostTool,
    TurnEnd,
}

impl HookEvent {
    /// The snake_case name, as in the config and `AgentEvent::HookFinished`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SessionStart => "session_start",
            Self::PreTool => "pre_tool",
            Self::PostTool => "post_tool",
            Self::TurnEnd => "turn_end",
        }
    }
}

/// A hook (JSON `hooks.<id>`): a `sh -c` command that gets a JSON object on stdin and decides
/// with its exit code (2 blocks, appends or continues).
#[derive(Debug, Clone, PartialEq, Deserialize, serde::Serialize)]
pub struct HookConfig {
    pub event: HookEvent,
    pub command: String,
    /// `pre_tool`/`post_tool` only: tool-name wildcards it applies to; `None` = every tool.
    #[serde(default)]
    pub tools: Option<Vec<String>>,
    /// Killed (process group) after this; default 60 s.
    #[serde(default = "default_hook_timeout")]
    pub timeout_ms: u64,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// The plugin directory of a hook a plugin defines (`HAE_PLUGIN_DIR`); set by the loader,
    /// never read from JSON.
    #[serde(skip)]
    pub plugin_dir: Option<std::path::PathBuf>,
}

fn default_hook_timeout() -> u64 {
    60_000
}

fn default_true() -> bool {
    true
}

/// Permission rules in OpenCode config form, converted to an ordered [`Ruleset`]:
/// `"allow"` → `{"*": allow}`; `{"bash": "ask"}` → `bash`/`*`/ask;
/// hae's own permission rules, before every other rule (`hae_core::default_ruleset`, where the
/// contract is described). Kept here so the loader can name a project rule that tries to loosen
/// them (T30-006).
pub fn default_rules() -> Vec<PermissionRule> {
    use PermissionAction::*;
    let rule = |permission: &str, pattern: &str, action| PermissionRule {
        permission: permission.to_owned(),
        pattern: pattern.to_owned(),
        action,
    };
    vec![
        rule("*", "*", Allow),
        rule(keys::DOOM_LOOP, "*", Ask),
        rule(keys::EXTERNAL_DIRECTORY, "*", Ask),
        rule(keys::MCP_PROJECT_SERVER, "*", Ask),
        rule(keys::READ, "*.env", Ask),
        rule(keys::READ, "*.env.*", Ask),
        rule(keys::READ, "*.env.example", Allow),
        rule(keys::PROJECT_CODE, "*", Ask),
    ]
    .into_iter()
    .chain(CONFIG_FILES.iter().map(|p| rule(keys::EDIT, p, Ask)))
    .collect()
}

/// Wildcard match: `*` → any run, `?` → one char, `\` normalised to `/`, anchored; a pattern
/// ending in ` *` also matches without the suffix (`git *` matches `git`).
pub fn wildcard_match(input: &str, pattern: &str) -> bool {
    let input: Vec<char> = input.replace('\\', "/").chars().collect();
    let pattern = pattern.replace('\\', "/");
    if let Some(bare) = pattern.strip_suffix(" *")
        && glob(&input, &bare.chars().collect::<Vec<_>>())
    {
        return true;
    }
    glob(&input, &pattern.chars().collect::<Vec<_>>())
}

/// Iterative glob with single-star backtracking (linear in practice, no regex).
fn glob(input: &[char], pattern: &[char]) -> bool {
    let (mut i, mut p) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while i < input.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, i));
                p += 1;
            }
            Some(&c) if c == '?' || c == input[i] => {
                i += 1;
                p += 1;
            }
            _ => match star {
                Some((sp, si)) => {
                    p = sp + 1;
                    i = si + 1;
                    star = Some((sp, si + 1));
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

/// A path the built-in rules ask for before its content is read (a `.env` file: `*.env`, `*.env.*`,
/// not `*.env.example`), in any case. The one definition of a `.env` file: the `read` ask, the
/// engine's own readers ([`crate::opened::read_in`]) and the isolation's rows
/// ([`crate::child::EnvRule`]) all come from [`default_rules`].
pub fn guarded_read(path: &str) -> bool {
    static RULES: std::sync::LazyLock<Vec<(String, bool)>> =
        std::sync::LazyLock::new(|| read_rules(""));
    let path = path.to_lowercase();
    RULES
        .iter()
        .rev()
        .find(|(pattern, _)| wildcard_match(&path, pattern))
        .is_some_and(|(_, open)| !open)
}

/// The built-in `read` rules in order (the last match decides), each pattern after `prefix`, and
/// whether it lets the file be read unasked.
pub fn read_rules(prefix: &str) -> Vec<(String, bool)> {
    default_rules()
        .into_iter()
        .filter(|r| r.permission == keys::READ)
        .map(|r| {
            (
                format!("{prefix}{}", r.pattern),
                r.action == PermissionAction::Allow,
            )
        })
        .collect()
}

/// Project-relative `edit` patterns of the config and extension files hae loads at the next
/// start (written unasked, the model could persist its own rules or instructions), and of the
/// git files that make a later `git` command run code.
pub const CONFIG_FILES: &[&str] = &[
    "hae.json",
    "hae.jsonc",
    ".hae/*",
    "*/hae.json",
    "*/hae.jsonc",
    "*/.hae/*",
    // the old names, still loaded for one release (`crate::legacy`)
    "sentinel.json",
    "sentinel.jsonc",
    ".sentinel/*",
    "*/sentinel.json",
    "*/sentinel.jsonc",
    "*/.sentinel/*",
    // T54-021: files a later ordinary command runs code from, without naming them: `git status`
    // runs `core.fsmonitor`, an alias, a hook or a filter these set (T54B §10).
    ".git/config",
    ".git/config.worktree",
    ".git/hooks/*",
    ".git/info/attributes",
    ".gitattributes",
    ".gitmodules",
    "*/.git/config",
    "*/.git/config.worktree",
    "*/.git/hooks/*",
    "*/.git/info/attributes",
    "*/.gitattributes",
    "*/.gitmodules",
];

/// `{"bash": {"*": "ask", "git *": "allow"}}` → one rule per pattern **in file order**.
/// `~` / `$HOME` at a pattern start expand to the home directory.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PermissionConfig(pub Ruleset);

impl<'de> Deserialize<'de> for PermissionConfig {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        use serde_json::Value;

        let rule = |permission: &str, pattern: &str, action: Value| {
            PermissionAction::deserialize(action)
                .map(|action| PermissionRule {
                    permission: permission.to_owned(),
                    pattern: crate::paths::expand_home(pattern),
                    action,
                })
                .map_err(D::Error::custom)
        };
        // serde_json `preserve_order` keeps object keys in file order here.
        let rules = match Value::deserialize(deserializer)? {
            Value::Null => Vec::new(),
            action @ Value::String(_) => vec![rule("*", "*", action)?],
            Value::Object(keys) => {
                let mut rules = Vec::new();
                for (permission, value) in keys {
                    match value {
                        Value::Object(patterns) => {
                            for (pattern, action) in patterns {
                                rules.push(rule(&permission, &pattern, action)?);
                            }
                        }
                        action => rules.push(rule(&permission, "*", action)?),
                    }
                }
                rules
            }
            other => {
                return Err(D::Error::custom(format!(
                    "expected an action or an object, found {other}"
                )));
            }
        };
        Ok(Self(Ruleset(rules)))
    }
}

/// ST2: the rules as the file writes them, `{permission: {pattern: action}}`. A permission that
/// comes back after another one is merged into its first place, so the order between two
/// permissions is not kept: the host decides a rule change from the file's own text, never from
/// this (shown only).
impl serde::Serialize for PermissionConfig {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut out = serde_json::Map::new();
        for rule in &self.0.0 {
            let entry = out
                .entry(rule.permission.clone())
                .or_insert_with(|| serde_json::Value::Object(Default::default()));
            if let serde_json::Value::Object(patterns) = entry {
                patterns.insert(
                    rule.pattern.clone(),
                    serde_json::to_value(rule.action).map_err(serde::ser::Error::custom)?,
                );
            }
        }
        out.serialize(serializer)
    }
}

/// `compaction` section.
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct CompactionConfig {
    /// Auto-compact when the context is nearly full.
    pub auto: bool,
    /// Clear old tool outputs after each turn.
    pub prune: bool,
    /// Tokens kept free below the context window; `None` = `min(20_000, max_output)`.
    pub reserved_tokens: Option<u64>,
}

impl Default for CompactionConfig {
    fn default() -> Self {
        Self {
            auto: true,
            prune: false,
            reserved_tokens: None,
        }
    }
}

/// Global tool-output truncation limits.
#[derive(Debug, Clone, Copy, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct ToolOutputConfig {
    pub max_lines: usize,
    pub max_bytes: usize,
}

impl Default for ToolOutputConfig {
    fn default() -> Self {
        Self {
            max_lines: 2000,
            max_bytes: 50 * 1024,
        }
    }
}

/// TUI preferences.
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct TuiConfig {
    /// `"dark"`, `"light"` or `"auto"` (`None` = auto: `COLORFGBG`, else dark); any other
    /// value warns at load and counts as auto (TUI-DESIGN §3.3).
    pub theme: Option<String>,
    /// Draw the ASCII glyph set; `None` = automatic, ASCII when the locale is not UTF-8 (§3.4).
    pub ascii: Option<bool>,
    /// `"reduced"`: the seconds update every 5 s and text arrives a line at a time; `"full"` or
    /// `None` = full (`HAE_REDUCED_MOTION=1` also reduces it). Other values warn (§3.5).
    pub motion: Option<String>,
    /// For a screen reader (0.3.2): nothing moves by itself, each answer is written once, an ask is
    /// one line.
    pub screen_reader: bool,
    /// Show reasoning blocks expanded.
    pub show_thinking: bool,
    /// Action name → comma-separated key alternatives (`"none"` disables), merged over defaults.
    pub keybinds: BTreeMap<String, String>,
    /// Capture the mouse so the wheel scrolls; `false` leaves selection to the terminal.
    pub mouse: bool,
    /// The TUI's start permission mode; `None` = manual. Read from non-project layers only, and
    /// never `yolo` (`load` drops both with a warning); `hae run` ignores it.
    pub permission_mode: Option<PermissionMode>,
}

impl Default for TuiConfig {
    fn default() -> Self {
        Self {
            theme: None,
            ascii: None,
            motion: None,
            screen_reader: false,
            show_thinking: true,
            keybinds: BTreeMap::new(),
            mouse: true,
            permission_mode: None,
        }
    }
}

/// Front-end preferences shared by the web page and the TUI (UIB1).
#[derive(Debug, Clone, Default, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct UiConfig {
    /// Starred model ids, in the order they were starred: the model pickers list them first.
    /// Written by the picker's star through `/config set ui.favorite_models`.
    pub favorite_models: Vec<String>,
}

/// Self-improvement settings (docs/design/V0.1-EXTENSIONS.md §B6).
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct LearnConfig {
    /// Append one line of failure counts per turn to `<state_dir>/learn/ledger.jsonl`, read by
    /// `hae learn`. Local only, no text, arguments or paths.
    pub ledger: bool,
}

impl Default for LearnConfig {
    fn default() -> Self {
        Self { ledger: true }
    }
}

/// Evidence trace and verdict settings (docs/design/V0.2-ROADMAP.md §B4).
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct VerifyConfig {
    /// Write the evidence trace `<data_dir>/traces/<session>.jsonl`: counts, classes, paths and
    /// redacted commands of each turn, no tool output or model text.
    pub trace: bool,
    /// Extra directory names the working-tree scan after each `bash` call skips.
    pub ignore: Vec<String>,
    /// Compute the verdict of each completed turn and emit it (`turn_verdict`, the `[verdict]`
    /// line of `hae run --format text`). Only non-project layers decide it.
    pub report: bool,
    /// Project-relative globs the turn must not change (flag `protected_written`).
    pub protected: Vec<String>,
    /// Project-relative paths that must exist at turn end (flag `deliverable_missing`).
    pub deliverables: Vec<String>,
    /// The declared check: run with `sh -c` in the project root once per completed turn; exit 0
    /// is `verified`, anything else `failing` (and `hae run` exit 4). From a project layer it is
    /// project code (`LoadedConfig::project_verify`), run only once approved.
    pub command: Option<String>,
    /// The check's process group is killed after this (`timeout` → `failing`).
    pub timeout_ms: u64,
    /// One advisory reminder per turn when a turn about to end is `unchecked` or `failing` and no
    /// declared check ran; the model gets one more step. Only non-project layers decide it.
    pub remind: bool,
    /// `hae run` exits 4 when the verdict is `failing`, `unchecked` or `no_change`, even without
    /// a declared check. Only non-project layers decide it.
    pub strict: bool,
}

impl Default for VerifyConfig {
    fn default() -> Self {
        Self {
            trace: true,
            ignore: Vec::new(),
            report: true,
            protected: Vec::new(),
            deliverables: Vec::new(),
            command: None,
            timeout_ms: 300_000,
            remind: false,
            strict: false,
        }
    }
}

/// The knowledge core (docs/design/KNOWLEDGE-CORE.md §5.6). A project layer may only add
/// `exclude` globs, trim `languages` and turn `git` off; every other key is the user's.
#[derive(Debug, Clone, PartialEq, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct KnowledgeConfig {
    /// The store, the `knowledge` tool and the `<knowledge_map>` block.
    pub enabled: bool,
    /// The map block's budget in tokens (bytes / 4); 0 removes the block.
    pub map_tokens: u32,
    /// The longest `knowledge` tool answer, in characters.
    pub tool_max_chars: usize,
    /// Languages whose symbols are extracted (`rust`, `typescript`, `javascript`, `python`, `go`,
    /// `bash`, `swift`, `c`, `cpp`, `csharp`, `java`, `kotlin`, `ruby`, `php`, `markdown`); other
    /// files are `File` nodes only.
    pub languages: Vec<String>,
    /// Extra project-relative globs the walk skips.
    pub exclude: Vec<String>,
    /// Read the last 500 commits with a read-only `git log`.
    pub git: bool,
    pub max_files: usize,
    pub max_file_bytes: u64,
    pub max_nodes: u64,
    /// The hints between the map and the search tools: a note on a `grep`, `glob` or `list`
    /// result for a name the map holds, and the fallback line of an empty `knowledge` answer.
    pub hint: bool,
    /// RETR: the budget, in tokens (bytes / 4), of the map hits the engine attaches to a user
    /// message that names something on the map; 0 turns it off.
    pub retrieve_tokens: u32,
    pub model: KnowledgeModelConfig,
    /// `knowledge.chats` (docs/design/CHATS-IN-ONTOLOGY.md §10.3): chats on the map. Every key
    /// is the user's; a project layer cannot set any.
    pub chats: ChatsConfig,
}

impl Default for KnowledgeConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            map_tokens: 600,
            tool_max_chars: 6_000,
            languages: [
                "rust",
                "typescript",
                "javascript",
                "python",
                "go",
                "bash",
                "swift",
                "c",
                "cpp",
                "csharp",
                "java",
                "kotlin",
                "ruby",
                "php",
                "markdown",
            ]
            .map(String::from)
            .to_vec(),
            exclude: Vec::new(),
            git: true,
            max_files: 20_000,
            max_file_bytes: 1_048_576,
            max_nodes: 200_000,
            hint: true,
            retrieve_tokens: 400,
            model: KnowledgeModelConfig::default(),
            chats: ChatsConfig::default(),
        }
    }
}

/// `knowledge.chats` (CHATS-IN-ONTOLOGY.md §10.3): on by default, since a person working alone
/// gets the chats in the map (the owner's ruling); nothing here leaves the machine.
#[derive(Debug, Clone, PartialEq, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct ChatsConfig {
    /// Chats on the map. `false`: no chat row is written, the rows there are deleted at the
    /// next build (session files are not touched), the model tier does not run.
    pub enabled: bool,
    /// The long form of a turn, per side, in characters (300 to 4 000).
    pub turn_chars: u32,
    /// How many of the newest chats keep the long form (0: none, every chat as in 0.3.0).
    pub long_chats: u32,
    /// The "last changed in a chat on <day>" clause of the automatic retrieval block.
    pub retrieve: bool,
    /// 0 keeps; N empties the indexed text of chats older than N days (session files stay).
    pub retain_days: u32,
}

impl ChatsConfig {
    pub const TURN_CHARS_MIN: u32 = 300;
    pub const TURN_CHARS_MAX: u32 = 4_000;

    /// `turn_chars` inside its range.
    pub fn turn_chars(&self) -> u32 {
        (self.turn_chars).clamp(Self::TURN_CHARS_MIN, Self::TURN_CHARS_MAX)
    }
}

impl Default for ChatsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            turn_chars: 1_200,
            long_chats: 200,
            retrieve: true,
            retain_days: 0,
        }
    }
}

/// `knowledge.model`: the optional model tier (§3.2). It runs only with a person present (TUI,
/// web UI), never in `hae run`, `--auto`, plan mode or a subagent.
#[derive(Debug, Clone, PartialEq, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct KnowledgeModelConfig {
    /// `"turn_end"` (one call after each qualifying turn) or `"off"`.
    pub mode: String,
    /// A `provider/model` reference; `None` is the session's model. Another provider receives the
    /// turn's prompt and answer text.
    pub model: Option<String>,
    pub max_tokens_per_turn: u32,
    pub max_tokens_per_session: u32,
}

impl Default for KnowledgeModelConfig {
    fn default() -> Self {
        Self {
            mode: "turn_end".to_owned(),
            model: None,
            max_tokens_per_turn: 4_000,
            max_tokens_per_session: 60_000,
        }
    }
}

/// `team`: the team knowledge core (docs/design/KNOWLEDGE-CORE-2.md §5.3 to §5.5, §7, §8.3).
/// Every key is the user's own: a project layer cannot set any (a repository cannot make a
/// person publish).
#[derive(Debug, Clone, PartialEq, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct TeamConfig {
    /// The remote of the team knowledge repository; `None`: no team (0.3.0 has one team per
    /// person; a list comes with organizations in 0.3.2, audit F5).
    pub repository: Option<String>,
    /// `"ask"` (default), `"auto"` (shown in red), `"off"`: what the end of a session does (§5.4).
    pub publish: String,
    /// `"work"` (labels only, default) or `"notes"` (also the model tier's note texts).
    pub level: String,
    /// Path globs removed from a packet's `touched` and `commits`.
    pub redact: Vec<String>,
    /// Regexes removed from a packet's labels and titles (§5.4; TK0 amendment: the design names
    /// them beside the globs).
    pub redact_labels: Vec<String>,
    /// Minutes between background syncs while a surface is open and idle.
    pub sync_minutes: u32,
    /// Minutes without a turn that end a session for publishing (audit F6).
    pub idle_minutes: u32,
    /// The directive block's budget in tokens (bytes / 4); 0 removes the block.
    pub directives_tokens: u32,
    /// The directive block in `yolo` and `--auto` runs too (audit F9).
    pub directives_unattended: bool,
    /// Days without an event before a `doing` or `review` card is `stalled`.
    pub stalled_days: u32,
    /// Days a packet's file and symbol rows stay in the team store (audit F12).
    pub detail_days: u32,
    /// A team repository larger than this (MiB, as the forge reports it) is not cloned.
    pub max_clone_mib: u64,
    /// Packets from one author in one day beyond this are withheld (audit F13).
    pub max_packets_per_day: u32,
    /// Mirror pinned lanes to the forge's board field (0.3.x; off).
    pub board_write: bool,
    /// `team.chats` (CHATS-IN-ONTOLOGY.md §8.1): what of a chat the person may share.
    pub chats: TeamChatsConfig,
}

/// `team.chats` (CHATS-IN-ONTOLOGY.md §8.1, §10.3, audit finding 11): off by default, since
/// everything a team shares of a chat is off until the person turns it on. `share` counts only
/// from the person's own config file: the loader drops it from every other layer (a project,
/// a plugin, `HAE_CONFIG`, `HAE_CONFIG_CONTENT`, the CLI) and from every layer under a session.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct TeamChatsConfig {
    /// `"off"` (default), `"notes"`, `"excerpts"`: one gesture per piece, never automatic.
    pub share: String,
}

impl TeamChatsConfig {
    /// The level, `"off"` for any value that is not one of the three.
    pub fn level(&self) -> &str {
        match self.share.as_str() {
            level @ ("notes" | "excerpts") => level,
            _ => "off",
        }
    }
}

impl Default for TeamChatsConfig {
    fn default() -> Self {
        Self {
            share: "off".to_owned(),
        }
    }
}

impl Default for TeamConfig {
    fn default() -> Self {
        Self {
            repository: None,
            publish: "ask".to_owned(),
            level: "work".to_owned(),
            redact: [
                "**/.env*",
                "**/*secret*",
                "**/*credential*",
                "**/id_*",
                "**/*.pem",
                "**/*.key",
            ]
            .map(String::from)
            .to_vec(),
            redact_labels: Vec::new(),
            sync_minutes: 10,
            idle_minutes: 30,
            directives_tokens: 400,
            directives_unattended: false,
            stalled_days: 7,
            detail_days: 90,
            max_clone_mib: 512,
            max_packets_per_day: 100,
            board_write: false,
            chats: TeamChatsConfig::default(),
        }
    }
}

/// `forge.<host>`: one forge (docs/design/KNOWLEDGE-CORE-2.md §9).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct ForgeConfig {
    /// `github`, `gitlab`, `gitea`, `azure_devops`; `None`: GitHub for `github.com`.
    pub kind: Option<String>,
    /// An environment variable holding a personal access token (`{env:}`-style use, CI).
    pub token_env: Option<String>,
    /// The OAuth app's client id (a self-hosted forge's own app).
    pub client_id: Option<String>,
    /// The Entra tenant (Azure DevOps).
    pub tenant: Option<String>,
    /// 0.3.1 (GT0): this host may resolve to a private address (a forge on the person's own
    /// network). Never read from a project layer.
    pub allow_private: bool,
    /// 0.3.1 (GT0): a PEM file of the authority that signed this host's certificate, trusted for
    /// this host only. The loader expands `~` and drops a path that is not then absolute.
    pub ca_file: Option<String>,
}

/// Extension discovery settings (docs/design/V0.1-EXTENSIONS.md §B0).
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct ExtensionsConfig {
    /// Read agents and commands from the project's `.hae/`, `.opencode/` and `.claude/`
    /// directories. `false` for an untrusted clone or a benchmark that must stay neutral. Only
    /// non-project layers decide it.
    pub project: bool,
}

/// Skill discovery settings (docs/design/V0.1-EXTENSIONS.md §B2).
#[derive(Debug, Clone, Default, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct SkillsConfig {
    /// Extra skill roots, searched after the built-in ones: absolute, `~`-expanded, or relative
    /// to the defining config file's directory. A project layer's entries must stay inside the
    /// project.
    pub paths: Vec<String>,
}

/// Plugin settings (docs/design/V0.1-EXTENSIONS.md §B5).
#[derive(Debug, Clone, Default, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct PluginsConfig {
    /// Extra plugin directories, each applied just before the layer that lists it: absolute,
    /// `~`-expanded, or relative to that layer's file. A project layer's entries must stay inside
    /// the project.
    pub paths: Vec<String>,
    /// Plugin names not loaded, from every layer.
    pub disabled: Vec<String>,
}

impl Default for ExtensionsConfig {
    fn default() -> Self {
        Self { project: true }
    }
}

/// LSP diagnostics after `edit`/`write` (docs/design/V0.1-EXTENSIONS.md §B7).
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct LspConfig {
    /// Master switch; off by default (each edit waits for the server).
    pub enabled: bool,
    /// Longest wait for diagnostics after one edit.
    pub wait_ms: u64,
    /// Overrides of the built-in servers and custom servers, by id.
    pub servers: BTreeMap<String, LspServerConfig>,
}

impl Default for LspConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            wait_ms: 5_000,
            servers: BTreeMap::new(),
        }
    }
}

/// `lsp.servers.<id>`; `None` keeps the built-in's value.
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct LspServerConfig {
    pub enabled: bool,
    /// `[program, args…]`; required for a non-built-in id.
    pub command: Option<Vec<String>>,
    /// File extensions without dots.
    pub extensions: Option<Vec<String>>,
    /// Added to the process environment minus the `provider.api_key_env` names.
    pub env: BTreeMap<String, String>,
    /// `initializationOptions`.
    pub initialization: Option<serde_json::Value>,
}

impl Default for LspServerConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            command: None,
            extensions: None,
            env: BTreeMap::new(),
            initialization: None,
        }
    }
}
