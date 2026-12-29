//! The GitHub adapter (docs/design/KNOWLEDGE-CORE-2.md §9.2, first in 0.3.0), REST v3:
//! `GET /user`, `GET /users/{login}/ssh_signing_keys`, `GET /repos/{o}/{r}`,
//! `GET /repos/{o}/{r}/collaborators/{u}/permission` reading `role_name`,
//! `GET /orgs/{org}/teams/{slug}/memberships/{login}`, `GET /repos/{o}/{r}/issues?state=all&since=`
//! with `pull_request` marking PRs, `GET /repos/{o}/{r}/pulls/{n}`, `PATCH …/issues/{n}`,
//! `POST …/issues/{n}/comments` (verified against GitHub's REST pages on 2026-12-18; the URLs
//! are in docs/design/notes/TK3.md); TKL: `GET /orgs/{org}/repos`, `GET /users/{u}/repos`
//! (verified 2026-12-19, docs/design/notes/TKL.md).
//!
//! Every GET is conditional (`If-None-Match` from the cache at
//! `<data_dir>/forge-cache/<host>/<sha256 of URL>.json`, 0600; a 304 is not charged), `whoami`
//! is reused for an hour and `role`/`public_keys` for a day without asking; one request in
//! flight per host; 403/429 with `Retry-After`, `x-ratelimit-remaining: 0` or a reset time
//! block the host until then (answered from the cache meanwhile, never retried in a loop); no
//! redirect is followed; every URL passes [`check_url`]; a `Failed` text never holds a token or
//! a URL's credentials or query.

use std::path::Path;

use serde_json::{Value, json};

use crate::auth;
pub use crate::rest::{BACKOFF_SECS, closing_refs, format_time, references};
use crate::rest::{Flavour, Rest, Store, seg};
use crate::{
    Account, Forge, ForgeError, ForgeKind, ForgeRole, Page, ROLE_TTL, RateLimit, RepoInfo,
    RepoSlug, WHOAMI_TTL, WorkItem,
};

/// The media type GitHub recommends.
pub const ACCEPT: &str = "application/vnd.github+json";
/// The REST API version the adapter was written against (the one GitHub's pages show,
/// 2026-12-18).
pub const API_VERSION: &str = "2026-03-10";
/// Issues per page (GitHub's maximum).
pub const PER_PAGE: u32 = 100;
/// Haecceity's own OAuth app on github.com (device flow, expiring user tokens, no client secret;
/// registered 2026-12-19). Public: a client id is not a secret.
pub const GITHUB_COM_CLIENT_ID: &str = "Ov23liHO9E8RhUSHtl8X";

/// The OAuth app to sign in to `host` with: the user config's `forge.<host>.client_id` (project
/// layers never reach `forge`), else Haecceity's app for `github.com` exactly; no default for any
/// other host (a GitHub Enterprise Server registers its own app).
pub fn client_id(host: &str, config: Option<&hae_config::ForgeConfig>) -> Option<String> {
    config.and_then(|c| c.client_id.clone()).or_else(|| {
        host.eq_ignore_ascii_case("github.com")
            .then(|| GITHUB_COM_CLIENT_ID.to_owned())
    })
}

/// `api.github.com` for `github.com`; `https://<host>/api/v3` for GitHub Enterprise Server.
pub fn api_base(host: &str) -> String {
    if host.eq_ignore_ascii_case("github.com") {
        "https://api.github.com".to_owned()
    } else {
        format!("https://{host}/api/v3")
    }
}

/// HTTPS to a public name or address (`hae_net::ssrf::check_url`, T13), or plain HTTP to
/// this machine only (the fake forge in tests). Nothing else is ever sent a request.
pub fn check_url(url: &str) -> Result<url::Url, ForgeError> {
    let parsed = url::Url::parse(url)
        .map_err(|_| ForgeError::Failed(format!("not a URL: {}", auth::shown(url))))?;
    let ok = match parsed.scheme() {
        "http" => crate::host::loopback_http(&parsed),
        "https" => hae_net::ssrf::check_url(&parsed, &hae_net::Lists::default()).is_ok(),
        _ => false,
    };
    if ok {
        Ok(parsed)
    } else {
        Err(ForgeError::Failed(format!(
            "{} is not a forge address Haecceity sends requests to (HTTPS to a public host only)",
            hae_protocol::text::safe_url(url)
        )))
    }
}

/// A GitHub adapter for one host.
pub struct GitHub {
    /// The API root (tests: the fake forge's loopback URL).
    pub api: String,
    /// The requests, the cache and the token (shared with the Gitea adapter). Its host rule is
    /// that of `api`'s host (GT0): built with no config, so never `lan`.
    rest: Rest,
}

impl GitHub {
    pub fn new(host: &str, api: Option<String>) -> Self {
        let api = api
            .unwrap_or_else(|| api_base(host))
            .trim_end_matches('/')
            .to_owned();
        let rule = crate::host::github_rule_of(&api);
        Self {
            rest: Rest::new(host, rule, Flavour::GitHub),
            api,
        }
    }

    /// Use this personal access token (never stored, never shown).
    pub fn with_token(mut self, token: Option<String>) -> Self {
        self.rest.pat = token;
        self
    }

    /// Read (and refresh) the stored sign-in under `data_dir` and cache answers there. `oauth`
    /// is the OAuth host (`None`: `https://<host>`); `client_id` the app's, for refresh.
    pub fn with_store(
        mut self,
        data_dir: Option<&Path>,
        oauth: Option<String>,
        client_id: Option<String>,
    ) -> Self {
        self.rest.store = Store {
            data_dir: data_dir.map(Path::to_path_buf),
            oauth: oauth.unwrap_or_else(|| auth::oauth_base(&self.rest.host)),
            client_id,
        };
        self
    }

    /// The token a request would carry now, refreshed (and rotated in its file) when about to
    /// expire: for git's credential prompt (the team clone), which sends no API request.
    pub async fn current_token(&self) -> Result<Option<String>, ForgeError> {
        self.rest.current_token().await
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.api)
    }

    /// Whether `login` is an active member of `org`'s team `team` (`read:org`).
    pub async fn team_member(
        &self,
        org: &str,
        team: &str,
        login: &str,
    ) -> Result<bool, ForgeError> {
        let url = self.url(&format!(
            "/orgs/{}/teams/{}/memberships/{}",
            seg(org),
            seg(team),
            seg(login)
        ));
        match self.rest.get(&url, ROLE_TTL, false).await {
            Ok(entry) => Ok(entry.body["state"] == "active"),
            Err(ForgeError::NotFound) => Ok(false),
            Err(e) => Err(e),
        }
    }

    fn keys_url(&self, login: &str) -> String {
        self.url(&format!(
            "/users/{}/ssh_signing_keys?per_page={PER_PAGE}",
            seg(login)
        ))
    }

    /// Drops the cached signing keys of `login`: the next [`Forge::public_keys`] asks the forge
    /// (the one forced refresh after a signature failed against the cached list, audit F4).
    pub fn forget_keys(&self, login: &str) {
        if let Some(path) = self.rest.cache_path(&self.keys_url(login)) {
            let _ = std::fs::remove_file(path);
        }
    }

    async fn pull(&self, slug: &RepoSlug, number: u64) -> Result<Option<Value>, ForgeError> {
        let url = self.url(&format!("{}/pulls/{number}", self.rest.repo_path(slug)?));
        match self.rest.get(&url, 0, false).await {
            Ok(entry) => Ok(Some(entry.body)),
            Err(ForgeError::NotFound) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

/// `YYYY-MM-DDTHH:MM:SSZ` → Unix seconds.
pub fn parse_time(text: &str) -> Option<u64> {
    let b = text.as_bytes();
    if b.len() < 20 || b[4] != b'-' || b[10] != b'T' {
        return None;
    }
    let n = |r: std::ops::Range<usize>| text.get(r)?.parse::<i64>().ok();
    let days = crate::rest::days_from_civil(n(0..4)?, n(5..7)?, n(8..10)?);
    let secs = days * 86_400 + n(11..13)? * 3_600 + n(14..16)? * 60 + n(17..19)?;
    u64::try_from(secs).ok()
}

/// One entry of the issues list (no pull-request details yet).
fn work_item(v: &Value) -> Option<WorkItem> {
    crate::rest::work_item(v, parse_time)
}

/// `role_name` first (exact), the legacy `permission` for a custom role (§8.1).
fn role_of(body: &Value) -> ForgeRole {
    let by = |name: &str| match name {
        "admin" | "maintain" => Some(ForgeRole::Lead),
        "write" => Some(ForgeRole::Member),
        "read" | "triage" => Some(ForgeRole::Reader),
        "none" => Some(ForgeRole::None),
        _ => None,
    };
    body["role_name"]
        .as_str()
        .and_then(by)
        .or_else(|| body["permission"].as_str().and_then(by))
        .unwrap_or(ForgeRole::None)
}

/// The account of a `/user` answer.
fn account(v: &Value) -> Result<Account, ForgeError> {
    Ok(Account {
        login: v["login"]
            .as_str()
            .ok_or_else(|| ForgeError::Failed("/user has no login".into()))?
            .to_owned(),
        id: v["id"].as_u64().map(|id| id.to_string()),
        display: v["name"].as_str().map(str::to_owned),
    })
}

#[async_trait::async_trait]
impl Forge for GitHub {
    fn forget_keys(&self, login: &str) {
        GitHub::forget_keys(self, login);
    }
    fn kind(&self) -> ForgeKind {
        ForgeKind::GitHub
    }
    fn host(&self) -> &str {
        &self.rest.host
    }
    async fn whoami(&self) -> Result<Account, ForgeError> {
        let v = self
            .rest
            .get(&self.url("/user"), WHOAMI_TTL, false)
            .await?
            .body;
        account(&v)
    }
    async fn whoami_now(&self) -> Result<Account, ForgeError> {
        account(&(self.rest.uncached(&self.url("/user"), auth::BODY_MAX)).await?)
    }
    async fn repository(&self, slug: &RepoSlug) -> Result<RepoInfo, ForgeError> {
        let v = self
            .rest
            .get(&self.url(&self.rest.repo_path(slug)?), 0, false)
            .await?
            .body;
        Ok(RepoInfo {
            slug: slug.clone(),
            id: v["id"].as_u64().map(|id| id.to_string()),
            default_branch: v["default_branch"].as_str().unwrap_or("main").to_owned(),
            organization: v["organization"]["login"].as_str().map(str::to_owned),
            has_issues: v["has_issues"].as_bool().unwrap_or(true),
            size_kib: v["size"].as_u64(),
        })
    }
    async fn role(&self, slug: &RepoSlug, login: &str) -> Result<ForgeRole, ForgeError> {
        let url = self.url(&format!(
            "{}/collaborators/{}/permission",
            self.rest.repo_path(slug)?,
            seg(login)
        ));
        match self.rest.get(&url, ROLE_TTL, false).await {
            Ok(entry) => Ok(role_of(&entry.body)),
            Err(ForgeError::NotFound) => Ok(ForgeRole::None),
            Err(e) => Err(e),
        }
    }
    async fn public_keys(&self, login: &str) -> Result<Vec<String>, ForgeError> {
        // shortcut: the first 100 signing keys only; a person with more is not expected.
        let entry = self.rest.get(&self.keys_url(login), ROLE_TTL, true).await?;
        Ok(entry
            .body
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|k| k["key"].as_str().map(str::to_owned))
            .collect())
    }
    async fn items(
        &self,
        slug: &RepoSlug,
        since: Option<u64>,
        cursor: Option<String>,
    ) -> Result<Page<WorkItem>, ForgeError> {
        let path = self.rest.repo_path(slug)?;
        let url = match cursor {
            // A cursor is a `Link` URL the forge gave: only ever under the same API root.
            Some(next) if next.starts_with(&format!("{}/", self.api)) => next,
            Some(_) => {
                return Err(ForgeError::Failed(
                    "a page cursor for another address".into(),
                ));
            }
            None => {
                let mut url = self.url(&format!("{}/issues?state=all&per_page={PER_PAGE}", path));
                if let Some(since) = since {
                    url.push_str(&format!("&since={}", format_time(since)));
                }
                url
            }
        };
        let entry = self.rest.get(&url, 0, false).await?;
        let mut items = Vec::new();
        for raw in entry.body.as_array().into_iter().flatten() {
            let Some(mut item) = work_item(raw) else {
                continue;
            };
            item.references = crate::rest::item_references(raw, slug);
            if item.is_pull
                && let Some(pull) = self.pull(slug, item.number).await?
            {
                item.head_branch = pull["head"]["ref"].as_str().map(str::to_owned);
                item.merged = pull["merged"].as_bool().unwrap_or(item.merged);
                item.linked_issues = closing_refs(pull["body"].as_str().unwrap_or(""), slug);
            }
            items.push(item);
        }
        Ok(Page {
            items,
            next: entry.next,
        })
    }
    async fn close_item(
        &self,
        slug: &RepoSlug,
        number: u64,
        comment: Option<&str>,
    ) -> Result<(), ForgeError> {
        let url = self.url(&format!("{}/issues/{number}", self.rest.repo_path(slug)?));
        if let Some(text) = comment {
            self.comment(slug, number, text).await?;
        }
        self.rest
            .write(
                reqwest::Method::PATCH,
                &url,
                json!({"state": "closed", "state_reason": "completed"}),
            )
            .await
    }
    async fn comment(&self, slug: &RepoSlug, number: u64, text: &str) -> Result<(), ForgeError> {
        let url = self.url(&format!(
            "{}/issues/{number}/comments",
            self.rest.repo_path(slug)?
        ));
        self.rest
            .write(reqwest::Method::POST, &url, json!({"body": text}))
            .await
    }
    async fn create_item(
        &self,
        slug: &RepoSlug,
        title: &str,
        body: &str,
    ) -> Result<crate::CreatedItem, ForgeError> {
        let url = self.url(&format!("{}/issues", self.rest.repo_path(slug)?));
        self.rest.create_issue(&url, title, body).await
    }
    fn limits(&self) -> RateLimit {
        self.rest.limits()
    }
    /// `GET /orgs/{org}/repos?type=all`, and for an owner that is no organization (404)
    /// `GET /users/{username}/repos?type=owner` (both `per_page` ≤ 100, `Link` pages;
    /// https://docs.github.com/en/rest/repos/repos, read 2026-12-19).
    async fn collaborators(
        &self,
        slug: &RepoSlug,
        cursor: Option<String>,
    ) -> Result<Page<crate::Collaborator>, ForgeError> {
        let page = crate::page_number(cursor)?;
        let url = self.url(&format!(
            "{}/collaborators?per_page={PER_PAGE}&page={page}",
            self.rest.repo_path(slug)?
        ));
        let body = self
            .rest
            .uncached(&url, crate::COLLABORATORS_PAGE_MAX)
            .await?;
        let items = crate::collaborators_of(&body, |c| c["role_name"].as_str().map(str::to_owned));
        let full = body
            .as_array()
            .is_some_and(|a| a.len() >= PER_PAGE as usize);
        Ok(Page {
            items,
            next: full.then(|| (page + 1).to_string()),
        })
    }
    async fn repositories(
        &self,
        owner: &str,
        cursor: Option<String>,
    ) -> Result<Page<RepoSlug>, ForgeError> {
        let entry = match cursor {
            Some(next) if next.starts_with(&format!("{}/", self.api)) => {
                self.rest.get(&next, 0, false).await?
            }
            Some(_) => {
                return Err(ForgeError::Failed(
                    "a page cursor for another address".into(),
                ));
            }
            None => {
                let org = format!("/orgs/{}/repos?type=all&per_page={PER_PAGE}", seg(owner));
                match self.rest.get(&self.url(&org), 0, false).await {
                    Err(ForgeError::NotFound) => {
                        let user =
                            format!("/users/{}/repos?type=owner&per_page={PER_PAGE}", seg(owner));
                        self.rest.get(&self.url(&user), 0, false).await?
                    }
                    other => other?,
                }
            }
        };
        let items = (entry.body.as_array().into_iter().flatten())
            .filter(|r| !r["archived"].as_bool().unwrap_or(false))
            .filter_map(|r| {
                Some(RepoSlug {
                    host: self.rest.host.clone(),
                    owner: r["owner"]["login"].as_str()?.to_owned(),
                    name: r["name"].as_str()?.to_owned(),
                })
            })
            .collect();
        Ok(Page {
            items,
            next: entry.next,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_round_trip() {
        for t in [0, 951_782_400, 1_765_530_000, 1_798_761_599] {
            assert_eq!(parse_time(&format_time(t)), Some(t), "{t}");
        }
        assert_eq!(format_time(1_765_530_000), "2025-12-12T09:00:00Z");
        assert_eq!(parse_time("2026-12-12T09:00:00Z"), Some(1_797_066_000));
        assert_eq!(parse_time("yesterday"), None);
    }

    #[test]
    fn links_and_closing_keywords() {
        let link = r#"<https://api.github.com/x?page=2>; rel="next", <https://api.github.com/x?page=5>; rel="last""#;
        assert_eq!(
            crate::rest::next_link(link).as_deref(),
            Some("https://api.github.com/x?page=2")
        );
        assert_eq!(
            crate::rest::next_link(r#"<https://a/x?page=1>; rel="prev""#),
            None
        );
        let slug = RepoSlug::parse("github.com/acme/billing").unwrap();
        assert_eq!(
            closing_refs(
                "Closes #1. Also fixes #7, resolves acme/billing#9 and fixes other/repo#3; see #4",
                &slug
            ),
            vec![1, 7, 9]
        );
    }

    #[test]
    fn roles_from_role_name_then_permission() {
        let r = |v: Value| role_of(&v);
        assert_eq!(
            r(json!({"permission": "write", "role_name": "maintain"})),
            ForgeRole::Lead
        );
        assert_eq!(
            r(json!({"permission": "admin", "role_name": "admin"})),
            ForgeRole::Lead
        );
        assert_eq!(
            r(json!({"permission": "write", "role_name": "write"})),
            ForgeRole::Member
        );
        assert_eq!(
            r(json!({"permission": "read", "role_name": "triage"})),
            ForgeRole::Reader
        );
        assert_eq!(
            r(json!({"permission": "write", "role_name": "auditor"})),
            ForgeRole::Member
        );
        assert_eq!(
            r(json!({"permission": "none", "role_name": "none"})),
            ForgeRole::None
        );
    }

    #[test]
    fn only_https_public_or_loopback_http() {
        assert!(check_url("https://api.github.com/user").is_ok());
        assert!(check_url("http://127.0.0.1:9/user").is_ok());
        for bad in [
            "http://api.github.com/user",
            "https://10.0.0.1/user",
            "https://localhost/user",
            "http://user:pw@127.0.0.1/x",
            "file:///etc/passwd",
        ] {
            assert!(check_url(bad).is_err(), "{bad}");
        }
    }
}
