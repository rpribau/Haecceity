//! The Gitea adapter (`forge.<host>.kind: "gitea"`; docs/design/V0.3.1.md §3.5, GT2), REST under
//! `https://<host>/api/v1` (docs/research/gitea-adapter.md §2 and §7 are the specification):
//! `GET /user`; `GET /repos/{o}/{r}` (`permissions` of the caller, `owner.type`);
//! `GET /repos/{o}/{r}/collaborators/{u}/permission` (403 for another person unless the caller is
//! a repository admin, C4); `GET /users/{u}/keys?limit=50&page=N` (a token is required, C3);
//! `GET /repos/{o}/{r}/issues?state=all&limit=50&page=N&since=` (both kinds, newest created
//! first, times with offsets, C5, C8); `GET /repos/{o}/{r}/pulls/{n}` for the head branch and the
//! closing references; `PATCH …/issues/{n}` (answers 201) and `POST …/issues/{n}/comments`;
//! `POST /repos/{o}/{r}/issues` (0.3.2 FI1);
//! `GET /orgs/{org}/repos`, else `GET /users/{u}/repos`.
//!
//! Every request carries `Authorization: Bearer <token>`; there is no anonymous request at all
//! (`REQUIRE_SIGNIN_VIEW`). Page cursors are page numbers, never the `Link` header (built from
//! `ROOT_URL`, C10). No `If-None-Match` (Gitea honours none, C7). No redirect is followed, the
//! discovery document is never read, and every request goes through GT0's pinned client for the
//! host's own rule (`forge.<host>.allow_private`, `ca_file`).

use std::path::Path;

use serde_json::{Value, json};

use crate::auth;
use crate::host::HostRule;
use crate::rest::{Flavour, Rest, Store, closing_refs, format_time, parse_time, seg};
use crate::{
    Account, BODY_HEAD_MAX, Forge, ForgeError, ForgeKind, ForgeRole, Page, ROLE_TTL, RateLimit,
    RepoInfo, RepoSlug, WHOAMI_TTL, WorkItem,
};

/// Gitea's `MAX_RESPONSE_ITEMS`: `limit` is clamped to it (C9), so a full page has this many.
pub const LIMIT: usize = 50;
/// `since` is moved this much earlier: the issue list comes from the indexer, which may lag.
pub const SINCE_OVERLAP: u64 = 60;
/// At most this many pages of one person's keys are read (a hostile server could page forever).
const KEY_PAGES: u32 = 20;
/// The most of one key page read, the most keys one login keeps, and the longest key accepted: a
/// person has a handful, an OpenSSH key is under 1 KiB (T58-012: 20 full answers held 678 MB).
const KEYS_PAGE_MAX: usize = 1 << 20;
const KEYS_MAX: usize = 100;
const KEY_MAX: usize = 16 << 10;

/// `https://<host>/api/v1`: a Gitea's REST root.
pub fn api_base(host: &str) -> String {
    format!("https://{host}/api/v1")
}

/// A Gitea adapter for one host.
pub struct Gitea {
    /// The API root (tests: the fake Gitea's loopback URL plus `/api/v1`).
    pub api: String,
    rest: Rest,
}

impl Gitea {
    /// An adapter for `host` under the host rule of no config (no opt-in, no extra root); see
    /// [`Gitea::with_rule`].
    pub fn new(host: &str, api: Option<String>) -> Self {
        let api = api
            .unwrap_or_else(|| api_base(host))
            .trim_end_matches('/')
            .to_owned();
        let rule = HostRule {
            host: host.to_ascii_lowercase(),
            policy: hae_net::ssrf::HostPolicy::default(),
            github: false,
        };
        Self {
            rest: Rest::new(host, rule, Flavour::Gitea),
            api,
        }
    }

    /// Use this host rule (`host::rule` of `forge.<host>`: the opt-in and the root) for every
    /// request, the refresh included.
    pub fn with_rule(mut self, rule: HostRule) -> Self {
        self.rest.rule = rule;
        self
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

    /// The token a request would carry now, refreshed through this host's own rule (and
    /// rotated in its file) when about to expire: for git's credential prompt (the team clone),
    /// which sends no API request (audit finding 10).
    pub async fn current_token(&self) -> Result<Option<String>, ForgeError> {
        self.rest.current_token().await
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.api)
    }

    /// The cache name of every page of `login`'s keys, so [`Gitea::forget_keys`] drops them all.
    fn keys_key(&self, login: &str) -> String {
        format!("gitea-keys:{}", login.to_ascii_lowercase())
    }

    /// Drops the cached keys of `login`: the next [`Forge::public_keys`] asks the forge (the
    /// one forced refresh after a signature failed against the cached list, audit F4).
    pub fn forget_keys(&self, login: &str) {
        if let Some(path) = self.rest.cache_path(&self.keys_key(login)) {
            let _ = std::fs::remove_file(path);
        }
    }

    /// The page a cursor names (`None`: the first); anything but a number ≥ 2 is refused.
    fn page_of(cursor: Option<String>) -> Result<u32, ForgeError> {
        match cursor {
            None => Ok(1),
            Some(c) => c
                .parse::<u32>()
                .ok()
                .filter(|p| *p >= 2)
                .ok_or_else(|| ForgeError::Failed("not a page cursor of this forge".into())),
        }
    }

    /// The next cursor after a page of `count` entries: a full page may have a successor.
    fn next_of(page: u32, count: usize) -> Option<String> {
        (count >= LIMIT).then(|| (page + 1).to_string())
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

/// `n` characters of `text` at most.
fn cut(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}

/// One entry of the issues list, its title and labels cut as its body is.
fn work_item(v: &Value) -> Option<WorkItem> {
    let mut item = crate::rest::work_item(v, parse_time)?;
    item.title = cut(&item.title, BODY_HEAD_MAX);
    for label in &mut item.labels {
        *label = cut(label, BODY_HEAD_MAX);
    }
    Some(item)
}

/// The permission endpoint's level (`permission`, equal to `role_name` on Gitea).
fn role_of(body: &Value) -> ForgeRole {
    match body["permission"].as_str().unwrap_or("") {
        "owner" | "admin" => ForgeRole::Lead,
        "write" => ForgeRole::Member,
        "read" => ForgeRole::Reader,
        _ => ForgeRole::None,
    }
}

/// The caller's own level from `GET /repos/{o}/{r}`'s `permissions`.
fn own_role(repo: &Value) -> ForgeRole {
    let p = &repo["permissions"];
    let set = |k: &str| p[k].as_bool().unwrap_or(false);
    if set("admin") {
        ForgeRole::Lead
    } else if set("push") {
        ForgeRole::Member
    } else if set("pull") {
        ForgeRole::Reader
    } else {
        ForgeRole::None
    }
}

/// The account of a `/user` answer.
fn account(v: &Value) -> Result<Account, ForgeError> {
    Ok(Account {
        login: v["login"]
            .as_str()
            .ok_or_else(|| ForgeError::Failed("/user has no login".into()))?
            .to_owned(),
        id: v["id"].as_u64().map(|id| id.to_string()),
        display: v["full_name"]
            .as_str()
            .filter(|n| !n.is_empty())
            .map(str::to_owned),
    })
}

#[async_trait::async_trait]
impl Forge for Gitea {
    fn kind(&self) -> ForgeKind {
        ForgeKind::Gitea
    }
    fn host(&self) -> &str {
        &self.rest.host
    }
    fn forget_keys(&self, login: &str) {
        Gitea::forget_keys(self, login);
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
        let owner = &v["owner"];
        Ok(RepoInfo {
            slug: slug.clone(),
            id: v["id"].as_u64().map(|id| id.to_string()),
            default_branch: v["default_branch"].as_str().unwrap_or("main").to_owned(),
            organization: (owner["type"] == "Organization")
                .then(|| owner["login"].as_str().map(str::to_owned))
                .flatten(),
            has_issues: v["has_issues"].as_bool().unwrap_or(true),
            size_kib: v["size"].as_u64(),
        })
    }
    /// (1) The caller: its `permissions` on the repository. (2) The owner of a personal
    /// repository (`owner.type == "User"`, the login exactly as Gitea spells it): Lead. (3) Anyone
    /// else: the permission endpoint, whose 403 (a member asking about another person, C4) is
    /// `Forbidden` (the roster decides) and whose 404 is `None`.
    async fn role(&self, slug: &RepoSlug, login: &str) -> Result<ForgeRole, ForgeError> {
        let path = self.rest.repo_path(slug)?;
        let repo = match self.rest.get(&self.url(&path), ROLE_TTL, false).await {
            Ok(entry) => entry.body,
            Err(ForgeError::NotFound) => return Ok(ForgeRole::None),
            Err(e) => return Err(e),
        };
        if self.whoami().await?.login == login {
            return Ok(own_role(&repo));
        }
        let owner = &repo["owner"];
        if owner["type"] == "User" && owner["login"].as_str() == Some(login) {
            return Ok(ForgeRole::Lead);
        }
        let url = self.url(&format!("{path}/collaborators/{}/permission", seg(login)));
        match self.rest.get(&url, ROLE_TTL, false).await {
            Ok(entry) => Ok(role_of(&entry.body)),
            Err(ForgeError::NotFound) => Ok(ForgeRole::None),
            Err(e) => Err(e),
        }
    }
    /// Every page of `login`'s SSH keys (Gitea has one list, no signing-only keys, D2), kept as
    /// one cache entry for a day.
    async fn public_keys(&self, login: &str) -> Result<Vec<String>, ForgeError> {
        let key = self.keys_key(login);
        let cached = self.rest.cached(&key);
        let now = auth::now();
        if let Some(entry) = &cached
            && entry.fetched_at + ROLE_TTL > now
        {
            return Ok(lines(&entry.body));
        }
        let mut keys: Vec<String> = Vec::new();
        for page in 1..=KEY_PAGES {
            let url = self.url(&format!(
                "/users/{}/keys?limit={LIMIT}&page={page}",
                seg(login)
            ));
            let body = match self.rest.uncached(&url, KEYS_PAGE_MAX).await {
                Ok(body) => body,
                Err(ForgeError::Offline | ForgeError::RateLimited(_)) if cached.is_some() => {
                    return Ok(lines(&cached.expect("checked").body));
                }
                Err(e) => return Err(e),
            };
            let full = body.as_array().is_some_and(|a| a.len() >= LIMIT);
            for key in lines(&body).into_iter().filter(|k| k.len() <= KEY_MAX) {
                if keys.len() == KEYS_MAX {
                    break;
                }
                keys.push(key);
            }
            if !full || keys.len() == KEYS_MAX {
                break;
            }
        }
        let body = Value::Array(keys.iter().map(|k| json!({ "key": k })).collect());
        self.rest.keep(&crate::rest::Entry {
            url: key,
            etag: None,
            next: None,
            fetched_at: now,
            body,
        });
        Ok(keys)
    }
    async fn items(
        &self,
        slug: &RepoSlug,
        since: Option<u64>,
        cursor: Option<String>,
    ) -> Result<Page<WorkItem>, ForgeError> {
        let page = Self::page_of(cursor)?;
        let mut url = self.url(&format!(
            "{}/issues?state=all&limit={LIMIT}&page={page}",
            self.rest.repo_path(slug)?
        ));
        if let Some(since) = since {
            url.push_str(&format!(
                "&since={}",
                format_time(since.saturating_sub(SINCE_OVERLAP))
            ));
        }
        let entry = self.rest.get(&url, 0, false).await?;
        let raw = entry.body.as_array().cloned().unwrap_or_default();
        let mut items = Vec::new();
        for v in &raw {
            let Some(mut item) = work_item(v) else {
                continue;
            };
            item.references = crate::rest::item_references(v, slug);
            if item.is_pull
                && let Some(pull) = self.pull(slug, item.number).await?
            {
                item.head_branch = pull["head"]["ref"].as_str().map(|b| cut(b, BODY_HEAD_MAX));
                item.linked_issues = closing_refs(pull["body"].as_str().unwrap_or(""), slug);
            }
            items.push(item);
        }
        Ok(Page {
            items,
            next: Self::next_of(page, raw.len()),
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
            .write(reqwest::Method::PATCH, &url, json!({"state": "closed"}))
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
        RateLimit::default()
    }
    async fn collaborators(
        &self,
        slug: &RepoSlug,
        cursor: Option<String>,
    ) -> Result<Page<crate::Collaborator>, ForgeError> {
        let page = crate::page_number(cursor)?;
        let url = self.url(&format!(
            "{}/collaborators?limit={LIMIT}&page={page}",
            self.rest.repo_path(slug)?
        ));
        let body = self
            .rest
            .uncached(&url, crate::COLLABORATORS_PAGE_MAX)
            .await?;
        let count = body.as_array().map_or(0, Vec::len);
        let mut items = crate::collaborators_of(&body, |_| None);
        // T99-002: Gitea's collaborators are only those added by hand. In an organisation the
        // people who can push come from its teams, and only the assignees name them (one list, no
        // pages). A caller who may not read it keeps the collaborators.
        if page == 1 {
            let url = self.url(&format!("{}/assignees", self.rest.repo_path(slug)?));
            match self
                .rest
                .uncached(&url, crate::COLLABORATORS_PAGE_MAX)
                .await
            {
                Ok(body) => {
                    for c in crate::collaborators_of(&body, |_| None) {
                        if !items.iter().any(|i| i.login == c.login) {
                            items.push(c);
                        }
                    }
                }
                Err(ForgeError::Forbidden | ForgeError::NotFound) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(Page {
            items,
            next: Self::next_of(page, count),
        })
    }
    async fn repositories(
        &self,
        owner: &str,
        cursor: Option<String>,
    ) -> Result<Page<RepoSlug>, ForgeError> {
        let page = Self::page_of(cursor)?;
        let query = format!("repos?limit={LIMIT}&page={page}");
        let org = self.url(&format!("/orgs/{}/{query}", seg(owner)));
        let entry = match self.rest.get(&org, 0, false).await {
            Err(ForgeError::NotFound) => {
                let user = self.url(&format!("/users/{}/{query}", seg(owner)));
                self.rest.get(&user, 0, false).await?
            }
            other => other?,
        };
        let raw = entry.body.as_array().cloned().unwrap_or_default();
        let items = (raw.iter())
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
            next: Self::next_of(page, raw.len()),
        })
    }
}

/// The OpenSSH lines of a key list.
fn lines(body: &Value) -> Vec<String> {
    (body.as_array().into_iter().flatten())
        .filter_map(|k| k["key"].as_str().map(str::to_owned))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constructors_and_cursors() {
        let g = Gitea::new("git.home.arpa", None)
            .with_store(None, None, Some("id".into()))
            .with_token(Some("pat".into()));
        assert_eq!(g.api, "https://git.home.arpa/api/v1");
        assert_eq!((g.kind(), g.host()), (ForgeKind::Gitea, "git.home.arpa"));
        let g = Gitea::new("x", Some("http://127.0.0.1:9/api/v1/".into()));
        assert_eq!(g.api, "http://127.0.0.1:9/api/v1");
        assert_eq!(Gitea::page_of(None).unwrap(), 1);
        assert_eq!(Gitea::page_of(Some("3".into())).unwrap(), 3);
        for bad in ["1", "0", "https://elsewhere/x?page=2", "-2", ""] {
            assert!(Gitea::page_of(Some(bad.into())).is_err(), "{bad}");
        }
        assert_eq!(Gitea::next_of(1, LIMIT).as_deref(), Some("2"));
        assert_eq!(Gitea::next_of(4, LIMIT - 1), None);
    }

    #[test]
    fn roles_from_levels() {
        for (level, role) in [
            ("owner", ForgeRole::Lead),
            ("admin", ForgeRole::Lead),
            ("write", ForgeRole::Member),
            ("read", ForgeRole::Reader),
            ("none", ForgeRole::None),
            ("maintain", ForgeRole::None),
        ] {
            assert_eq!(role_of(&json!({"permission": level})), role, "{level}");
        }
        let own = |a, p, r| own_role(&json!({"permissions": {"admin": a, "push": p, "pull": r}}));
        assert_eq!(own(true, true, true), ForgeRole::Lead);
        assert_eq!(own(false, true, true), ForgeRole::Member);
        assert_eq!(own(false, false, true), ForgeRole::Reader);
        assert_eq!(own(false, false, false), ForgeRole::None);
        assert_eq!(own_role(&json!({})), ForgeRole::None);
    }
}
