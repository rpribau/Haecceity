//! Forge adapters (docs/design/KNOWLEDGE-CORE-2.md §9): one trait over GitHub, Gitea/Forgejo,
//! GitLab and Azure DevOps. TK0 landed the trait, the types and `ForgeError` exactly as §9.1
//! writes them (FROZEN); TK3 fills `github.rs` and `auth.rs` (GitHub ships first, 0.3.0); the
//! others are 0.3.1 and 0.3.2.
//!
//! Every adapter: conditional requests (`ETag`/`If-None-Match`) with a response cache at
//! `<data_dir>/forge-cache/<host>/<sha256 of URL>.json` (0600), `role` and `public_keys` cached
//! 24 h with one forced refresh when a signature fails against the cached list, `whoami` 1 h;
//! backoff on 403/429 honouring `Retry-After` and the reset header; one request in flight per
//! host; a `Failed` text passes `text::safe_url` before it is shown; every URL passes the forge host
//! rule (`host`, 0.3.1 GT0: resolved, checked and pinned); no redirects.

pub mod auth;
pub mod gitea;
pub mod github;
pub mod host;
mod rest;
#[cfg(feature = "test-support")]
pub mod test_support;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForgeKind {
    GitHub,
    GitLab,
    Gitea,
    AzureDevOps,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoSlug {
    pub host: String,
    pub owner: String,
    pub name: String,
} // Azure: owner = org/project

impl RepoSlug {
    /// The slug of a `repo:<host>/<owner>/<name>` key or a `<host>/<owner>/<name>` id (the
    /// owner is every part between the host and the last one, for Azure's `org/project`).
    pub fn parse(key: &str) -> Option<RepoSlug> {
        let id = key.strip_prefix("repo:").unwrap_or(key);
        let (host, rest) = id.split_once('/')?;
        let (owner, name) = rest.rsplit_once('/')?;
        (!host.is_empty() && !owner.is_empty() && !name.is_empty()).then(|| RepoSlug {
            host: host.to_owned(),
            owner: owner.to_owned(),
            name: name.to_owned(),
        })
    }

    /// `repo:<host>/<owner>/<name>`.
    pub fn key(&self) -> String {
        format!("repo:{}/{}/{}", self.host, self.owner, self.name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForgeRole {
    Lead,
    Member,
    Reader,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub login: String,
    pub id: Option<String>,
    pub display: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoInfo {
    pub slug: RepoSlug,
    pub id: Option<String>,
    pub default_branch: String,
    pub organization: Option<String>,
    pub has_issues: bool,
    /// The repository's size in KiB as the forge reports it (GitHub's `size`); the team clone's
    /// size check (audit F13). TK6, additive.
    pub size_kib: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkItem {
    pub number: u64,
    pub title: String,
    /// The body's first [`BODY_MAX`] characters, and a line saying so when there are more.
    pub body_head: String,
    pub state: ItemState,
    pub labels: Vec<String>,
    pub assignees: Vec<String>,
    pub milestone: Option<String>,
    pub updated_at: u64,
    pub url: String,
    pub is_pull: bool,
    pub linked_issues: Vec<u64>,
    /// The other cards its title and its whole body name (T97-002), at most [`REFERENCES_MAX`].
    pub references: Vec<Reference>,
    pub head_branch: Option<String>,
    pub merged: bool,
}

/// A card a text names: `repo:<host>/<owner>/<name>` and its number there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    pub repository: String,
    pub number: u64,
    /// A closing keyword (`Closes`, `Fixes`, `Resolves`) stands right before it.
    pub closes: bool,
}

/// `WorkItem::references` is cut to this many.
pub const REFERENCES_MAX: usize = 64;

/// `WorkItem::body_head` is cut to this many characters (T100-005): an issue's acceptance
/// criteria are its last lines, and at 300 they were always gone. What a tool answer has room for.
pub const BODY_MAX: usize = 4_000;

/// A title, a label and a branch's name are cut to this many characters.
pub const BODY_HEAD_MAX: usize = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemState {
    Open,
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RateLimit {
    pub remaining: Option<u32>,
    pub reset_at: Option<u64>,
}

#[async_trait::async_trait] // the workspace already uses async traits through `Provider`
pub trait Forge: Send + Sync {
    fn kind(&self) -> ForgeKind;
    fn host(&self) -> &str;
    async fn whoami(&self) -> Result<Account, ForgeError>;
    async fn repository(&self, slug: &RepoSlug) -> Result<RepoInfo, ForgeError>;
    async fn role(&self, slug: &RepoSlug, login: &str) -> Result<ForgeRole, ForgeError>;
    async fn public_keys(&self, login: &str) -> Result<Vec<String>, ForgeError>; // Err(Unsupported) where the forge has none
    async fn items(
        &self,
        slug: &RepoSlug,
        since: Option<u64>,
        cursor: Option<String>,
    ) -> Result<Page<WorkItem>, ForgeError>;
    async fn close_item(
        &self,
        slug: &RepoSlug,
        number: u64,
        comment: Option<&str>,
    ) -> Result<(), ForgeError>;
    async fn comment(&self, slug: &RepoSlug, number: u64, text: &str) -> Result<(), ForgeError>;
    /// Opens an issue (0.3.2 FI1), additive. Never tried twice, by the adapter or a caller: when
    /// the forge may have opened it all the same the error is [`ForgeError::Unconfirmed`].
    async fn create_item(
        &self,
        _slug: &RepoSlug,
        _title: &str,
        _body: &str,
    ) -> Result<CreatedItem, ForgeError> {
        Err(ForgeError::Unsupported)
    }
    /// [`Forge::whoami`] asked now, past the cached answer (0.3.2 FI1), additive: whom a write
    /// that names its author would be sent as, also right after a sign-in as someone else.
    async fn whoami_now(&self) -> Result<Account, ForgeError> {
        self.whoami().await
    }
    fn limits(&self) -> RateLimit;
    /// Drop the cached signing keys of `login`, so the next `public_keys` asks the forge: the
    /// one forced refresh after a failed signature (audit F4). TK6, additive: a forge without a
    /// cache has nothing to drop.
    fn forget_keys(&self, _login: &str) {}
    /// The repositories `owner` (an organization, else a user) holds on this host, archived ones
    /// left out, a page at a time (`cursor`: the forge's next page). TKL, additive: the mirror
    /// lists an organization of the roster's scope with it; a forge without a listing answers
    /// `Unsupported`.
    async fn repositories(
        &self,
        _owner: &str,
        _cursor: Option<String>,
    ) -> Result<Page<RepoSlug>, ForgeError> {
        Err(ForgeError::Unsupported)
    }
    /// The collaborators of `slug` as the forge lists them to the caller, a page at a time
    /// (`cursor`: the next page's number). TS1 (V0.3.1 §12), additive: the Team start page's
    /// people of the forge, read only on the person's click; each page read through a capped
    /// reader ([`COLLABORATORS_PAGE_MAX`]) and cached nowhere. A forge without one answers
    /// `Unsupported`.
    async fn collaborators(
        &self,
        _slug: &RepoSlug,
        _cursor: Option<String>,
    ) -> Result<Page<Collaborator>, ForgeError> {
        Err(ForgeError::Unsupported)
    }
}

/// The issue a [`Forge::create_item`] opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedItem {
    pub number: u64,
    /// Its page, on the adapter's own host; empty when the forge named another place.
    pub url: String,
}

/// One collaborator of a repository (TS1). Both fields are the forge's words: hostile data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collaborator {
    pub login: String,
    /// The forge's role name (GitHub's `role_name`); `None` where the forge gives none (Gitea).
    pub role: Option<String>,
}

/// The most of one collaborators page read (T58-002's capped reader): a hundred entries are far
/// below it.
pub const COLLABORATORS_PAGE_MAX: usize = 1 << 20;

/// The page number of a collaborators cursor (`None`: the first page).
pub(crate) fn page_number(cursor: Option<String>) -> Result<u32, ForgeError> {
    match cursor {
        None => Ok(1),
        Some(c) => c
            .parse::<u32>()
            .ok()
            .filter(|p| (2..=1_000).contains(p))
            .ok_or_else(|| ForgeError::Failed("not a page cursor of this forge".into())),
    }
}

/// The collaborators of one JSON page: each entry's `login` (a plain login only) and `role`.
pub(crate) fn collaborators_of(
    body: &serde_json::Value,
    role: fn(&serde_json::Value) -> Option<String>,
) -> Vec<Collaborator> {
    (body.as_array().into_iter().flatten())
        .filter_map(|c| {
            let login = c["login"].as_str()?;
            (!login.is_empty() && login.chars().count() <= 100).then(|| Collaborator {
                login: login.to_owned(),
                role: role(c).filter(|r| r.chars().count() <= 40),
            })
        })
        .collect()
}

/// The words of a [`ForgeError::Unconfirmed`] that is a time-out.
pub const NO_ANSWER: &str = "the forge did not answer in time";

#[derive(Debug, thiserror::Error)]
pub enum ForgeError {
    #[error("needs sign-in (web page: Settings › Team and forges, or hae forge login <host>)")]
    NeedsLogin,
    #[error("forbidden")]
    Forbidden,
    #[error("not found")]
    NotFound,
    #[error("rate limited until {0}")]
    RateLimited(u64),
    #[error("offline")]
    Offline,
    #[error("unsupported on this forge")]
    Unsupported,
    /// The request to open an issue may have done it: no answer in time, one cut off, or one that
    /// is no refusal (FI1). The text is ours, never the forge's words.
    #[error("{0}")]
    Unconfirmed(String),
    #[error("{0}")]
    Failed(String), // never carries a token or a URL with credentials
}

/// `<data_dir>/forge-cache`: conditional-request cache files.
pub const CACHE_DIR: &str = "forge-cache";
/// `role` and `public_keys` answers are reused this long (seconds).
pub const ROLE_TTL: u64 = 24 * 3_600;
/// `whoami` answers are reused this long (seconds).
pub const WHOAMI_TTL: u64 = 3_600;
/// The board's poll interval (seconds; §14 Q15).
pub const POLL_SECS: u64 = 300;

/// Tests only: `HAE_FORGE_TEST_URL=http://127.0.0.1:<port>` points every host's API and
/// OAuth endpoints at the fake forge (the config has no API-root key). Ignored unless it is
/// plain HTTP to this machine, so it can never send a token elsewhere; ignored entirely in a
/// release build (0.3.1, audit note 29: every test runs a debug build).
pub const TEST_URL_ENV: &str = "HAE_FORGE_TEST_URL";

/// The loopback URL of [`TEST_URL_ENV`], when set and loopback, in a debug build.
pub fn test_url() -> Option<String> {
    test_url_from(std::env::var(TEST_URL_ENV).ok(), cfg!(debug_assertions))
}

fn test_url_from(value: Option<String>, debug: bool) -> Option<String> {
    let url = value.filter(|_| debug)?;
    (url.starts_with("http://") && github::check_url(&url).is_ok())
        .then(|| url.trim_end_matches('/').to_owned())
}

/// Drops the cached signing keys of `login` on `host` under `data_dir`, so the next
/// `public_keys` asks the forge: the one forced refresh after a signature failed against the
/// cached list (audit F4). A no-op for a forge without a cache entry.
pub fn forget_keys(host: &str, data_dir: &std::path::Path, login: &str) {
    // Both adapters' names: the kind is not known here, and a name of the other kind matches no file.
    github::GitHub::new(host, test_url())
        .with_store(Some(data_dir), None, None)
        .forget_keys(login);
    gitea::Gitea::new(host, None)
        .with_store(Some(data_dir), None, None)
        .forget_keys(login);
}

/// The adapter for `host` as the config describes it (`forge.<host>`; GitHub for `github.com`
/// without one; Gitea for `kind: "gitea"`, compared without case and never inferred from the
/// host, under the host rule of `forge.<host>`). `Err(Unsupported)` for a kind not built yet. The token is the PAT of
/// `forge.<host>.token_env` when set, else the stored sign-in under `data_dir` (refreshed with
/// `forge.<host>.client_id`, or Haecceity's own app for `github.com`); answers are cached under `data_dir`.
pub fn adapter(
    host: &str,
    config: Option<&hae_config::ForgeConfig>,
    data_dir: Option<&std::path::Path>,
) -> Result<std::sync::Arc<dyn Forge>, ForgeError> {
    if !auth::safe_name(host) {
        return Err(ForgeError::Failed(format!(
            "{} is not a forge host name",
            auth::shown(host)
        )));
    }
    if let Some(dir) = data_dir {
        host::drop_stale_cache(dir, host, config);
    }
    let kind = config.and_then(|c| c.kind.as_deref());
    let test = test_url();
    if kind.is_some_and(|k| k.eq_ignore_ascii_case("gitea")) {
        let forge = gitea::Gitea::new(host, test.as_ref().map(|t| format!("{t}/api/v1")))
            .with_rule(host::rule(host, config)?)
            .with_store(data_dir, test, config.and_then(|c| c.client_id.clone()))
            .with_token(auth::pat(config));
        return Ok(std::sync::Arc::new(forge));
    }
    let github = match kind {
        Some(k) => k.eq_ignore_ascii_case("github"),
        None => host.eq_ignore_ascii_case("github.com"),
    };
    if !github {
        return Err(ForgeError::Unsupported);
    }
    let forge = github::GitHub::new(host, test.clone())
        .with_store(data_dir, test, github::client_id(host, config))
        .with_token(auth::pat(config));
    Ok(std::sync::Arc::new(forge))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 0.3.1: the test hook is loopback plain HTTP only, and nothing in a release build.
    #[test]
    fn the_test_url_is_ignored_in_release_builds() {
        let url = || Some("http://127.0.0.1:4000/".to_owned());
        assert_eq!(
            test_url_from(url(), true).as_deref(),
            Some("http://127.0.0.1:4000")
        );
        assert_eq!(test_url_from(url(), false), None);
        assert_eq!(
            test_url_from(Some("https://127.0.0.1:4000".into()), true),
            None
        );
        assert_eq!(test_url_from(Some("http://example.org".into()), true), None);
        assert_eq!(test_url_from(None, true), None);
    }

    #[test]
    fn slugs_from_keys() {
        let s = RepoSlug::parse("repo:github.com/acme/billing").unwrap();
        assert_eq!(
            (s.host.as_str(), s.owner.as_str(), s.name.as_str()),
            ("github.com", "acme", "billing")
        );
        assert_eq!(s.key(), "repo:github.com/acme/billing");
        let azure = RepoSlug::parse("dev.azure.com/org/project/repo").unwrap();
        assert_eq!(azure.owner, "org/project");
        assert_eq!(RepoSlug::parse("repo:github.com/acme"), None);
        assert_eq!(RepoSlug::parse("repo:local"), None);
    }
}
