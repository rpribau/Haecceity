//! Configuration for Haecceity.
//!
//! [`load`] discovers the config layers, parses each JSONC file to a `serde_json::Value`,
//! deep-merges them in precedence order, applies `{env:VAR}` / `{file:path}` substitution and
//! deserialises the result into [`Config`]. File locations and precedence are specified in
//! `docs/ARCHITECTURE.md` §6. `schema.rs` (the typed config) is a frozen contract; `load.rs`
//! and `paths.rs` signatures are frozen, their bodies are this crate's work package.

pub mod child;
mod discover;
pub mod forge_ca;
pub mod frontmatter;
pub mod import;
pub mod keys;
pub mod legacy;
mod load;
pub mod marks;
pub mod mcp_write;
pub mod opened;
mod paths;
pub mod places;
mod plugins;
pub mod projects;
mod providers;
mod readiness;
mod schema;
pub mod secrets;
pub mod settings;
pub mod settings_log;
mod skills;
pub mod snippets;
#[cfg(unix)]
pub mod tree;
pub mod web;
pub mod write;

pub use discover::BUILTIN_AGENTS;
pub use hae_protocol::UNDER_SESSION;
pub use load::{
    ConfigError, ConfigLayer, ConfigOrigin, ItemSource, LoadOptions, LoadedConfig, Piece, Written,
    display_path, escapes_root, fields_of, load, mcp_file, merge_values, parse_jsonc, substitute,
    within,
};
pub use paths::{PAIRING_DIR, config_dir, data_dir, expand_home, state_dir};
pub use plugins::PluginInfo;
pub use providers::{
    BUILTIN_PROVIDERS, BuiltinProvider, CLAUDE_LOGIN_ENV, CLAUDE_SUBSCRIPTION, DEFAULT_PROVIDER,
    builtin_key_names,
};
pub use readiness::{BUILTIN_TOOLS, HERMES_TOOLS, readiness};
pub use schema::{
    AgentConfig, AgentMode, CONFIG_FILES, CONFIG_SCHEMA_VERSION, ChatsConfig, CommandConfig,
    CompactionConfig, Config, DEFAULT_BASE_URL, DEFAULT_MODEL, Dialect, ExtensionsConfig,
    FoldersConfig, ForgeConfig, HookConfig, HookEvent, IsolationConfig, KnowledgeConfig,
    KnowledgeModelConfig, LearnConfig, LspConfig, LspServerConfig, McpCatalogConfig,
    McpOAuthConfig, McpServerConfig, McpServerOptions, ModelOverride, Offer, OnOff,
    PermissionConfig, PluginsConfig, ProviderConfig, ProviderEntry, SkillsConfig, SubagentsConfig,
    TeamChatsConfig, TeamConfig, TerminalConfig, ToolOutputConfig, TuiConfig, UiConfig,
    UpdateConfig, VerifyConfig, default_rules, guarded_read, read_rules, wildcard_match,
};
pub use skills::{
    INSTALLED_STATUS, InstalledSkill, MAX_SKILLS, SkillInfo, discover_skills, read_skill_dir,
};
pub use web::WebConfig;
