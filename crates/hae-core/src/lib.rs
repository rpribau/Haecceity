//! The engine: everything between a user prompt and the final answer, with no UI dependency.
//!
//! A front end calls [`spawn`] and then talks to the engine only through the
//! `hae_protocol::{Op, AgentEvent}` channels in [`EngineHandle`]. The loop is described in
//! `docs/ARCHITECTURE.md` §4.

mod agent;
pub mod attach;
// AT3b: beside `attach.rs`, which is AT3a's to write.
#[path = "attach/folder.rs"]
pub mod attach_folder;
pub mod blobs;
pub mod checkpoints;
mod command;
pub mod commands;
mod compaction;
mod engine;
mod error;
mod gate;
mod gate_words;
mod hooks;
pub mod isolation;
// KC0b: the knowledge core's engine glue (KC4) and model tier adapter (KC3).
pub mod chat_forget;
pub mod chat_partly;
pub mod chat_prov;
pub mod chat_read;
pub mod knowledge;
pub mod knowledge_model;
mod learn;
mod ledger;
mod lsp;
mod mcp_prompt;
mod memory;
pub mod notes;
mod permission;
mod prompt;
mod queue;
pub mod responder;
pub mod retrieve;
mod retry;
pub mod rewind;
mod run;
mod session;
mod session_search;
mod skill;
mod snippets;
mod staging;
mod steer;
mod task;
pub mod team;
pub mod team_forge;
mod team_issue;
pub mod team_links;
mod team_names;
pub mod team_read;
pub mod team_start;
mod trace;
mod trust_state;
mod trust_store;
mod verdict;
pub mod web;
mod written;

pub use agent::{AgentProfile, builtin_agents, builtin_rules, new_chat_agent, resolve_agents};
pub use command::{expand_command, shell_made_by_argument};
pub use compaction::{
    PRUNE_MINIMUM_TOKENS, PRUNE_PROTECT_TOKENS, PRUNED_TOOL_OUTPUT, estimate_tokens, is_overflow,
    prune, trace_digest,
};
pub use engine::{EngineDeps, EngineHandle, spawn, spawn_with_mode};
pub use error::CoreError;

/// T94-001: what a person is told at once when the project is their home folder, or holds it.
pub fn home_warning(root: &std::path::Path) -> Option<&'static str> {
    hae_knowledge::home_or_above(root).then_some(
        "the project is your home folder: its files are not read into the knowledge graph, and \
         searches are slow; start hae in a project folder",
    )
}
/// `hae mcp get --probe` and `test` (MC4): the binary reaches hae-mcp only through core.
pub use hae_mcp::auth as mcp_auth;
/// 0.3.1 MC3: the host's catalog verbs reach the registry client, the URL type and the S19 secret
/// filter through core (hae-host has no manifest line for them).
pub use hae_mcp::catalog as mcp_catalog;
pub use hae_mcp::probe as mcp_probe;
pub use hae_mcp::timeouts as mcp_timeouts;
pub use hae_web::{Url, secrets as web_secrets};
pub use learn::{LEARNED_CAP, LEARNED_FILE, read_learned};
pub use ledger::{LEDGER_VERSION, Ledger, ModelReport, Report, TurnRecord, rotated, summarize};
pub use lsp::lsp_statuses;
pub use permission::{
    PERSON_VERBS, PermissionManager, default_ruleset, evaluate, note_secret_files, person_verb,
    secret_file_warning, secret_files, wildcard_match,
};
pub use prompt::{EnvInfo, MAX_STEPS_PROMPT, build_system_prompt, load_instructions};
pub use responder::Responder;
pub use retry::backoff_delay;
pub use run::install_door;
pub use session::{
    ChatHead, ChatHeads, SESSION_FORMAT_VERSION, SESSION_FORMAT_WENT_BACK, Session, SessionStore,
    SessionSummary,
};
pub use session_search::{
    Found, Hit, MAX_SESSIONS, hide_credentials as hide_session_credentials,
    search as search_sessions,
};
pub use task::{EXPLORE_BUDGET, EXPLORE_BUDGET_WITH_MAP, TASK_BUDGET, person_subagents};
pub use trace::{
    CallClass, ExitStatus, LOOK_ONLY, MAX_TRACE_BYTES, TRACE_FORMAT_VERSION, Trace, TraceHeader,
    TraceRecord, TreeDelta, left, redact_command, scan_tree, standing,
};
pub use trust_store::{
    ApprovalFields, StoredApproval, TRUST_STORE_VERSION, TrustContext, TrustStore, WrittenForm,
    content_not_bound, default_store_root, entry_key, entry_name, hashed_text, item_hash,
    loads_code, plugin_item, skill_content_hash, skill_files, skill_item, store_root,
    team_key_item, team_store_dir, user_store_dir,
};
pub use verdict::{judge, summary};
