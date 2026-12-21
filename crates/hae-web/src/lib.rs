//! `hae-web`: the web engine (docs/design/WEB-ENGINE.md §2.3, §3.6-§3.10).
//!
//! Owners: WE3 `extract/`, `passages`; WE5 `registry`, `adapters/`; WE6 `planner`, `discover`, `secrets`; WE7
//! `rank`, `result`, `injection`; WE9 this file and `engine` (the orchestration: `Web::plan`, `search`, `fetch`,
//! the provenance guard, the counters). `index` is final in WE0.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

pub use hae_net::{Net, Url};
pub use tokio_util::sync::CancellationToken;

pub mod adapters;
pub mod discover;
pub mod engine;
pub mod extract;
pub mod index;
pub mod injection;
pub mod passages;
pub mod planner;
pub mod rank;
pub mod registry;
pub mod result;
pub mod secrets;

pub use adapters::{Hit, Package, SourceError, SourceQuery};
pub use index::{
    DateTime, Index, IndexHit, IndexQuery, IndexStats, Kind, Page, PageSignals, same_host,
};
pub use passages::Passage;
pub use planner::{Class, Plan, QueryRefused};
pub use registry::Registry;
pub use result::{Coverage, FetchRefused, FetchResult, Outcome, ResultItem, SearchResult};

/// The engine. One per process, shared by every session, subagent, `/web` command and the crawler.
pub struct Web {
    net: Arc<Net>,
    registry: Registry,
    index: Option<Arc<dyn Index>>,
    cfg: WebConfig,
    discovery: discover::Discovery,
    /// Per session (a subagent counts under its parent's id): `/web on|off`, counters, seen URLs.
    sessions: std::sync::Mutex<std::collections::HashMap<String, engine::SessionState>>,
    pdf: extract::PdfRunner,
}

/// The engine settings derived from the `web` config section (§1.4); `hae-core/src/web.rs` builds it from
/// `hae-config`. The allow and deny lists are also the fetcher's (`NetConfig`): the engine uses them to plan
/// (a source outside them is skipped and named, S16) and to filter the local index at query time.
#[derive(Debug, Clone)]
pub struct WebConfig {
    pub searches_per_turn: u32,
    pub searches_per_session: u32,
    pub fetches_per_turn: u32,
    /// `webfetch` default timeout (`web.fetch.timeout_s`, ≤ 120 s).
    pub fetch_timeout: Duration,
    /// BCP 47 tag for `{lang}` (Wikimedia hosts); `None` = the system locale's language, else `en`.
    pub lang: Option<String>,
    /// `<config_dir>/web-sources/`, the user's own registry additions (never a project's).
    pub user_sources_dir: Option<PathBuf>,
    /// `web.enabled`: the tools are offered to a session that did not say `/web on|off`.
    pub enabled: bool,
    pub allow: hae_net::DomainList,
    pub deny: hae_net::DomainList,
    /// `web.sources.<id>` (a project layer can only have disabled one, `hae-config::web`).
    pub overrides: std::collections::BTreeMap<String, registry::Override>,
    /// `web.server.url` and the name of the variable holding its key.
    pub server: Option<Url>,
    pub server_key_env: Option<String>,
    /// S19: values of the variables the config marks as keys; a query or URL holding one is refused.
    pub key_values: Vec<String>,
    /// Q15; [`registry::API_DOCS_BASIS`] in every real build.
    pub api_docs_basis: bool,
}

impl Default for WebConfig {
    fn default() -> Self {
        WebConfig {
            searches_per_turn: 8,
            searches_per_session: 200,
            fetches_per_turn: 30,
            fetch_timeout: Duration::from_secs(30),
            lang: None,
            user_sources_dir: None,
            enabled: true,
            allow: Default::default(),
            deny: Default::default(),
            overrides: Default::default(),
            server: None,
            server_key_env: None,
            key_values: Vec::new(),
            api_docs_basis: registry::API_DOCS_BASIS,
        }
    }
}

/// `web_search` `category` (§1.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Reference,
    Docs,
    Code,
    Packages,
    Qa,
    Papers,
    Security,
    Standards,
    News,
}

/// `web_search` `recency` (§1.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Recency {
    Day,
    Week,
    Month,
    Year,
}

/// `webfetch` `format` (§1.1).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    #[default]
    Markdown,
    Text,
    /// The sanitised DOM, never the raw bytes.
    Html,
}

#[derive(Debug, Clone)]
pub struct SearchArgs {
    /// 1-300 characters.
    pub query: String,
    pub category: Option<Category>,
    /// Registry ids; overrides the planner.
    pub sources: Vec<String>,
    /// Bare host: search inside this host only.
    pub site: Option<String>,
    pub recency: Option<Recency>,
    /// 1..=8, default 5.
    pub max_results: u8,
    /// Default true: fetch the best pages and return their best passages.
    pub read: bool,
}

#[derive(Debug, Clone)]
pub struct FetchArgs {
    pub url: String,
    pub query: Option<String>,
    pub format: Format,
    pub offset: usize,
    /// ≤ 16,000.
    pub max_chars: usize,
    /// ≤ 120 s.
    pub timeout: Duration,
    /// The person typed this URL (`/web fetch`, CLI), so no unseen-URL ask applies.
    pub user_typed: bool,
}

#[derive(Debug, Clone)]
pub struct CallCtx {
    pub session: String,
    pub call: String,
    pub cancel: CancellationToken,
}
