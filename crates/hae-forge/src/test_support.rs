//! A scripted [`crate::Forge`] double for hae-core's tests (feature `test-support`;
//! docs/design/KNOWLEDGE-CORE-2.md §13.2 TK4 "Starts from"): answers from what the test put in,
//! records every write, and can be switched offline. No network, no token.

use std::collections::BTreeMap;
use std::sync::Mutex;

use crate::{
    Account, Forge, ForgeError, ForgeKind, ForgeRole, ItemState, Page, RateLimit, RepoInfo,
    RepoSlug, WorkItem,
};

/// A write the double received, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Write {
    Close {
        repo: String,
        number: u64,
        comment: Option<String>,
    },
    Comment {
        repo: String,
        number: u64,
        text: String,
    },
    Create {
        repo: String,
        title: String,
        body: String,
    },
}

#[derive(Default)]
struct State {
    offline: bool,
    login: String,
    roles: BTreeMap<String, ForgeRole>,
    keys: BTreeMap<String, Vec<String>>,
    /// `repo:<host>/<owner>/<name>` → its items.
    items: BTreeMap<String, Vec<WorkItem>>,
    writes: Vec<Write>,
    /// What the next `create_item` answers instead of opening the issue.
    create_fails: Option<ForgeError>,
    create_hangs: bool,
}

/// The double: `ScriptedForge::new("github.com", "alice")`, then `item`, `role`, `keys`.
pub struct ScriptedForge {
    host: String,
    state: Mutex<State>,
}

impl ScriptedForge {
    pub fn new(host: &str, login: &str) -> Self {
        Self {
            host: host.to_owned(),
            state: Mutex::new(State {
                login: login.to_owned(),
                ..State::default()
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Every call fails with [`ForgeError::Offline`] while `offline`.
    pub fn set_offline(&self, offline: bool) {
        self.lock().offline = offline;
    }

    /// The next `create_item` fails with `e`; the one after it works.
    pub fn fail_create(&self, e: ForgeError) {
        self.lock().create_fails = Some(e);
    }

    /// `create_item` takes the request and never answers.
    pub fn hang_create(&self) {
        self.lock().create_hangs = true;
    }

    /// Whom the token belongs to from now on.
    pub fn set_login(&self, login: &str) {
        self.lock().login = login.to_owned();
    }

    pub fn role(&self, login: &str, role: ForgeRole) {
        self.lock().roles.insert(login.to_owned(), role);
    }

    pub fn keys(&self, login: &str, keys: Vec<String>) {
        self.lock().keys.insert(login.to_owned(), keys);
    }

    /// Add or replace (by number) an item of `repo` (`repo:<host>/<owner>/<name>`).
    pub fn item(&self, repo: &str, item: WorkItem) {
        let mut s = self.lock();
        let items = s.items.entry(repo.to_owned()).or_default();
        items.retain(|i| i.number != item.number);
        items.push(item);
        items.sort_by_key(|i| i.number);
    }

    /// The writes received so far.
    pub fn writes(&self) -> Vec<Write> {
        self.lock().writes.clone()
    }

    fn online(&self) -> Result<(), ForgeError> {
        if self.lock().offline {
            Err(ForgeError::Offline)
        } else {
            Ok(())
        }
    }
}

/// An open issue numbered `number` with `title`, updated at `updated_at`.
pub fn issue(number: u64, title: &str, updated_at: u64) -> WorkItem {
    WorkItem {
        number,
        title: title.to_owned(),
        body_head: String::new(),
        state: ItemState::Open,
        labels: Vec::new(),
        assignees: Vec::new(),
        milestone: None,
        updated_at,
        url: format!("https://example.invalid/issues/{number}"),
        is_pull: false,
        linked_issues: Vec::new(),
        references: Vec::new(),
        head_branch: None,
        merged: false,
    }
}

#[async_trait::async_trait]
impl Forge for ScriptedForge {
    fn kind(&self) -> ForgeKind {
        ForgeKind::GitHub
    }

    fn host(&self) -> &str {
        &self.host
    }

    async fn whoami(&self) -> Result<Account, ForgeError> {
        self.online()?;
        Ok(Account {
            login: self.lock().login.clone(),
            id: None,
            display: None,
        })
    }

    async fn repository(&self, slug: &RepoSlug) -> Result<RepoInfo, ForgeError> {
        self.online()?;
        if !self.lock().items.contains_key(&slug.key()) {
            return Err(ForgeError::NotFound);
        }
        Ok(RepoInfo {
            slug: slug.clone(),
            id: None,
            default_branch: "main".to_owned(),
            organization: Some(slug.owner.clone()),
            has_issues: true,
            size_kib: None,
        })
    }

    async fn role(&self, _slug: &RepoSlug, login: &str) -> Result<ForgeRole, ForgeError> {
        self.online()?;
        Ok(self
            .lock()
            .roles
            .get(login)
            .copied()
            .unwrap_or(ForgeRole::None))
    }

    async fn public_keys(&self, login: &str) -> Result<Vec<String>, ForgeError> {
        self.online()?;
        Ok(self.lock().keys.get(login).cloned().unwrap_or_default())
    }

    async fn items(
        &self,
        slug: &RepoSlug,
        since: Option<u64>,
        _cursor: Option<String>,
    ) -> Result<Page<WorkItem>, ForgeError> {
        self.online()?;
        let items = (self.lock().items.get(&slug.key()).cloned())
            .ok_or(ForgeError::NotFound)?
            .into_iter()
            .filter(|i| since.is_none_or(|s| i.updated_at >= s))
            .collect();
        Ok(Page { items, next: None })
    }

    async fn close_item(
        &self,
        slug: &RepoSlug,
        number: u64,
        comment: Option<&str>,
    ) -> Result<(), ForgeError> {
        self.online()?;
        let mut s = self.lock();
        let item = (s.items.get_mut(&slug.key()))
            .and_then(|items| items.iter_mut().find(|i| i.number == number))
            .ok_or(ForgeError::NotFound)?;
        item.state = ItemState::Closed;
        s.writes.push(Write::Close {
            repo: slug.key(),
            number,
            comment: comment.map(str::to_owned),
        });
        Ok(())
    }

    async fn comment(&self, slug: &RepoSlug, number: u64, text: &str) -> Result<(), ForgeError> {
        self.online()?;
        let mut s = self.lock();
        let known =
            (s.items.get(&slug.key())).is_some_and(|i| i.iter().any(|i| i.number == number));
        if !known {
            return Err(ForgeError::NotFound);
        }
        s.writes.push(Write::Comment {
            repo: slug.key(),
            number,
            text: text.to_owned(),
        });
        Ok(())
    }

    /// The issue is in `items` afterwards, one above the highest number there.
    async fn create_item(
        &self,
        slug: &RepoSlug,
        title: &str,
        body: &str,
    ) -> Result<crate::CreatedItem, ForgeError> {
        self.online()?;
        if self.lock().create_hangs {
            std::future::pending::<()>().await;
        }
        let mut s = self.lock();
        if let Some(e) = s.create_fails.take() {
            return Err(e);
        }
        let items = s.items.entry(slug.key()).or_default();
        let number = items.iter().map(|i| i.number).max().unwrap_or(0) + 1;
        items.push(issue(number, title, 1));
        s.writes.push(Write::Create {
            repo: slug.key(),
            title: title.to_owned(),
            body: body.to_owned(),
        });
        Ok(crate::CreatedItem {
            number,
            url: format!(
                "https://{}/{}/{}/issues/{number}",
                self.host, slug.owner, slug.name
            ),
        })
    }

    fn limits(&self) -> RateLimit {
        RateLimit::default()
    }
}
