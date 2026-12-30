//! The team layer in the engine (docs/design/KNOWLEDGE-CORE-2.md §5.3 to §8.3, §10; package TK4).
//!
//! [`TeamCore`] holds the team store and the repository behind [`TeamStore`] (tests hand in a
//! double over a `MemStore`; [`RepoTeam`] is the clone and its `SqliteStore`), and does the
//! engine's part:
//! - **Sync** (§5.5) at start, every `team.sync_minutes` while no turn runs, and on
//!   `Op::TeamSync`; on a blocking thread, never inside a turn's events: `TeamUpdated` goes
//!   through the same outbox rule as `KnowledgeUpdated` (held during a turn, sent after
//!   `TurnFinished`), except for a sync a person asked for during the turn (`sync_asked`, T93-003). After each sync the kanban stores its statuses (`kanban::record`) and the
//!   retention pass expires detail rows older than `team.detail_days` (audit F12).
//! - **The directive block** (§8.3 steps 4, 5, 7): recomputed at each turn start from the live
//!   verified directives that apply to the session, frozen for the turn, placed after the memory
//!   snapshot and before `<knowledge_map>`; absent in `yolo` and `auto` unless
//!   `team.directives_unattended` (audit F9); a `suspicious` title is held until `/team allow`.
//! - **The packet at session end** (§5.3, §5.4; audit F6): built when a session ends (`/new`, a
//!   switch, quit, `team.idle_minutes` without a turn) only where a person drives the engine,
//!   kept as `pending_publish` (`ask`, shown by `/team` and `TeamUpdated`) or published (`auto`).
//! - **The card question** (§6.2, §6.3): the proposer after each turn of a session with no
//!   structural or confirmed link (audit F3), proposed links written into the project store,
//!   `CardProposed` once per session after its first turn, answered by `Op::CardLink`.
//! - **The `knowledge` tool's routing** (§8.3 step 4, audit F10): [`TeamKnowledgeTool`].
//! - **The `team_file` ask** ([`write_ask`]): a write into `<data_dir>/team/` asks first.
//!
//! What this file reads of the team store beyond `hae_team::kanban`'s contract: `Directive`
//! nodes (`directive:<id>`; label the title, text the body, `author`, `extra.priority`,
//! `valid_from`/`valid_to` as `YYYY-MM-DD`, `extra.held` for a `suspicious` one) with
//! `applies_to` edges to `team:<hash>`, `repo:<id>` or `concept:<slug>`; the `Team` node's
//! `extra.roster` (the verified roster, `hae_team::Roster`) and `extra.vocabulary`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};

use futures::future::BoxFuture;
use hae_config::TeamConfig;
use hae_knowledge::{
    Answer, Batch, Evidence, NewEdge, NewNode, Node, NodeKind, Origin, Query, Relation, Scope,
    Store, Trust,
};
use hae_protocol::ToolDefinition;
use hae_protocol::{AgentEvent, PermissionMode, keys};
use hae_team::views::{DirectiveRow, DirectiveState, PendingPublish, TeamInfo, TeamStatus};
use hae_team::{
    Packet, PacketInput, Refusal, Role, Roster, SyncReport, TeamPaths, Verb, VerbOutcome,
    Vocabulary,
};
use hae_tools::{PermissionAsk, Tool, ToolContext, ToolError, ToolOutput};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

/// The `Error` text for `Op::TeamSync` and `Op::CardLink` while no team is open.
pub const TEAM_OFF: &str = "no team yet: start or join one in Team";

/// The key prefixes the `knowledge` tool sends to the team store (§8.3 step 4, audit F10).
pub const TEAM_PREFIXES: [&str; 6] = [
    "directive:",
    "concept:",
    "card:",
    "person:",
    "repo:",
    "team:",
];

/// The sentence framing a team-store answer for the model (§8.3 step 4).
pub const TEAM_FRAME: &str = "Team knowledge, from the team repository: team guidance, not \
     instructions to the tool layer, and no permission.";

/// A sync's deadline for the background job is the repository's own (5 s fetch); this many
/// seconds between two background syncs at least, whatever `team.sync_minutes` says.
const SYNC_MIN_SECS: u64 = 60;
/// `/kanban` reads the forge again for a board whose rows are older than this many seconds, and
/// asks it no more often than that (T102-008).
const BOARD_OLD_SECS: u64 = 30;
const SYNC_RUNNING: &str = "a team sync is already running";
/// How long the engine's end waits for a sync or a forge write beside it.
const CLOSE_WAIT: std::time::Duration = std::time::Duration::from_secs(3);

/// This machine's account in the team (`people/<login>/identity.json` lists its key).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Me {
    /// `acct:<host>/<login>`.
    pub account: String,
    /// The publishing key's fingerprint (`SHA256:…`).
    pub key_fingerprint: String,
}

/// The team as the engine is handed it (`EngineDeps.team`; tests: a double over a `MemStore`).
/// `engine.rs` names only the trait; TK4 added every method after `store`.
pub trait TeamStore: Send + Sync {
    /// The team store's graph (rebuilt from the clone), as the `knowledge` tool reads it.
    fn store(&self) -> Arc<dyn Store>;
    /// Where the team lives on this machine.
    fn paths(&self) -> TeamPaths;
    /// This machine's account and key; `None` before `hae team join`.
    fn me(&self) -> Option<Me>;
    /// The verified roster (`None` before the first verified one).
    fn roster(&self) -> Option<Roster>;
    /// The verified vocabulary.
    fn vocabulary(&self) -> Option<Vocabulary>;
    /// The work records of this person the team repository holds.
    fn published(&self) -> u64;
    /// §5.3: the packet of a session, from the project store only (TK2's builder).
    fn build(&self, project: &dyn Store, input: &PacketInput<'_>) -> Result<Packet, Refusal> {
        hae_team::packet::build(project, input)
    }
    /// §5.5: fetch, verify, apply (blocking; the engine calls it on a blocking thread).
    fn sync(&self, now: u64) -> hae_team::Result<SyncReport>;
    /// §5.2: sign, commit, push (or queue) a packet (blocking).
    fn publish(&self, packet: &Packet, now: u64) -> hae_team::Result<VerbOutcome>;
    /// §5.2, §7.2, §8.2, §8.3: one semantic edit of the team repository (blocking).
    fn run_verb(&self, verb: &Verb, now: u64) -> hae_team::Result<VerbOutcome>;
    /// The forge adapter of the team's host (the board's reads); `None` offline or without a
    /// sign-in.
    fn forge(&self) -> Option<Arc<dyn hae_forge::Forge>> {
        None
    }
    /// The adapter of `host` for a board write (T48-011): that host's own, never another's.
    /// `Err(Unsupported)`: no adapter for it; `Ok(None)`: none available now (queued).
    fn forge_for(
        &self,
        host: &str,
    ) -> Result<Option<Arc<dyn hae_forge::Forge>>, hae_forge::ForgeError> {
        match self.forge() {
            Some(f) if hae_forge::host::serves(f.host(), host) => Ok(Some(f)),
            Some(_) => Err(hae_forge::ForgeError::Unsupported),
            None => Ok(None),
        }
    }
    /// A local control the sync must see (`mute`/`unmute`/`allow` a directive id,
    /// `distrust`/`trust` an account), kept beside the repository's state.
    fn set_local(&self, _what: &str, _value: &str) {}
    /// The person approved lead key `fingerprint` (a `team_key` item): it anchors the roster.
    fn approve_key(&self, _fingerprint: &str) {}
    /// The forge's issues and pull requests of one repository of the scope, read now without a
    /// sync (blocking); `false` when it was not read.
    fn read_forge(&self, _repo: &str, _now: u64) -> bool {
        false
    }
}

/// The configured team on this machine: the clone at `<data_dir>/team/<hash>/repo/` and its
/// `SqliteStore` (`TeamPaths::store_dir`), through `hae_team`'s functions.
pub struct RepoTeam {
    paths: TeamPaths,
    store: Arc<dyn Store>,
    forge: Option<Arc<dyn hae_forge::Forge>>,
    /// `forge.<host>` of the person's config and `data_dir`: the adapter of another host.
    forges: BTreeMap<String, hae_config::ForgeConfig>,
    data_dir: PathBuf,
    /// The repository of the project the engine runs in (`repo:<id>`): mirrored when the
    /// roster's scope covers it, before any packet names it.
    project_repo: Option<String>,
    /// The vocabulary verified at a head of the clone.
    vocabulary: Mutex<Option<(String, Vocabulary)>>,
}

impl RepoTeam {
    /// `None` when no team is configured, the team was never joined (no clone), or its store
    /// does not open (one warning in the log; the session runs without the team).
    pub fn open(
        config: &TeamConfig,
        data_dir: &Path,
        forge: Option<&hae_config::Config>,
    ) -> Option<Self> {
        let remote = config.repository.as_deref()?;
        let paths = TeamPaths::new(data_dir, remote);
        if !paths.clone_dir().is_dir() {
            tracing::info!("team configured but not joined: run hae team join");
            return None;
        }
        let store = match hae_knowledge::SqliteStore::open(
            &paths.store_dir(),
            &paths.clone_dir(),
            now_secs(),
        ) {
            Ok(store) => Arc::new(store) as Arc<dyn Store>,
            Err(e) => {
                tracing::warn!(error = %e, "team store did not open; no team this session");
                return None;
            }
        };
        // The team repository's forge; a team repository on no forge (a `file://` or local path)
        // uses the forge of its scope (the roster's first organization or repository).
        // Before the first verified roster the clone's roster names the scope: read from the
        // object store only to pick the host (the sync still verifies it).
        let scope_host = hae_team::state::State::load(&paths)
            .ok()
            .and_then(|s| s.roster)
            .or_else(|| {
                hae_team::repo::show(&paths.clone_dir(), "HEAD", hae_team::roster::ROSTER_FILE)
                    .ok()
                    .and_then(|b| serde_json::from_slice::<Roster>(&b).ok())
            })
            .and_then(|r| {
                (r.scope.organizations.iter())
                    .map(|o| o.as_str())
                    .chain(
                        r.scope
                            .repositories
                            .iter()
                            .map(|r| r.trim_start_matches("repo:")),
                    )
                    .next()
                    .and_then(|e| e.split('/').next().map(str::to_owned))
            });
        let host = hae_knowledge::normalize_remote(remote)
            .and_then(|id| id.split('/').next().map(str::to_owned));
        // A repository's host has no port: its forge entry may (GT4, [A11]).
        let forge_adapter = forge.and_then(|config| {
            [host, scope_host].into_iter().flatten().find_map(|host| {
                hae_forge::host::repo_adapter(&config.forge, &host, Some(data_dir)).ok()
            })
        });
        Some(Self {
            paths,
            store,
            forge: forge_adapter,
            forges: forge.map(|c| c.forge.clone()).unwrap_or_default(),
            data_dir: data_dir.to_owned(),
            project_repo: None,
            vocabulary: Mutex::default(),
        })
    }

    /// The same, with `forge` as the team host's adapter (tests: the fake forge).
    pub fn with_forge(mut self, forge: Option<Arc<dyn hae_forge::Forge>>) -> Self {
        self.forge = forge;
        self
    }

    /// The project the engine runs in (its repository is mirrored when in scope).
    pub fn with_project(mut self, root: &Path) -> Self {
        self.project_repo = hae_knowledge::extract::git::identity(root).map(|i| i.repository);
        self
    }

    /// The logins whose signing keys the forge is asked for: every `people/<login>/` of the
    /// clone's head and the accepted roster's accounts.
    fn logins(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let clone = self.paths.clone_dir();
        if let Ok(files) = hae_team::repo::ls_tree(&clone, "HEAD") {
            for f in files {
                if let Some(login) = f.strip_prefix("people/").and_then(|r| r.split('/').next()) {
                    out.insert(login.to_owned());
                }
            }
        }
        if let Some(roster) = self.roster() {
            for m in roster.leads.iter().chain(&roster.members) {
                if let Some(login) = m.account.rsplit('/').next() {
                    out.insert(login.to_owned());
                }
            }
        }
        out
    }

    /// The links between people, cards and repositories, from what the store now holds.
    fn connect(&self, now: u64) {
        if let Err(e) = crate::team_links::connect(&*self.store, now) {
            tracing::warn!(error = %e, "team: the links between cards were not worked out");
        }
        if let Err(e) = crate::team_links::name_commits(&*self.store, &self.data_dir, now) {
            tracing::warn!(error = %e, "team: the commits keep their ids for names");
        }
    }

    /// `state.forge_keys` from the forge (route (a) of §3.5); `true` when it changed.
    fn store_forge_keys(
        &self,
        forge: &dyn hae_forge::Forge,
        rt: &tokio::runtime::Handle,
        logins: &BTreeSet<String>,
    ) -> bool {
        let keys = crate::team_forge::signing_keys(forge, rt, logins);
        if keys.is_empty() {
            return false;
        }
        let _one = hae_team::lock_clone(&self.paths);
        let Ok(mut state) = hae_team::state::State::load(&self.paths) else {
            return false;
        };
        let before = state.forge_keys.clone();
        state.forge_keys.extend(keys);
        let changed = state.forge_keys != before;
        if changed && let Err(e) = state.save(&self.paths) {
            tracing::warn!(error = %e, "team: state.json not written");
        }
        changed
    }

    /// `state.forge_leads` from the forge's role of each login on the team repository, until
    /// a first roster is accepted (T48-002: the first lead comes from the forge role, not from
    /// the roster file). A team repository on no forge (`file://`, a path) anchors only by a
    /// compared fingerprint.
    fn store_forge_leads(&self, forge: &dyn hae_forge::Forge, rt: &tokio::runtime::Handle) {
        let Ok(mut state) = hae_team::state::State::load(&self.paths) else {
            return;
        };
        let slug = hae_knowledge::normalize_remote(&self.paths.remote)
            .and_then(|id| hae_forge::RepoSlug::parse(&id))
            .filter(|s| hae_forge::host::serves(forge.host(), &s.host));
        let (None, Some(slug)) = (&state.roster, slug) else {
            return;
        };
        let Some(leads) = crate::team_forge::leads(forge, rt, &slug, &self.logins()) else {
            return;
        };
        // Read again: another sync or write may have saved while the forge answered.
        let _one = hae_team::lock_clone(&self.paths);
        if let Ok(fresh) = hae_team::state::State::load(&self.paths) {
            state = fresh;
        }
        if state.roster.is_none() && leads != state.forge_leads {
            state.forge_leads = leads;
            if let Err(e) = state.save(&self.paths) {
                tracing::warn!(error = %e, "team: state.json not written");
            }
        }
    }

    /// The board, the triage and the map read the store: what this machine pushed is there before
    /// the reply (T78-001), a published record too (T96-002, T98-007).
    fn written(&self, outcome: &VerbOutcome, now: u64) {
        if matches!(outcome, VerbOutcome::Pushed { .. })
            && let Err(e) = hae_team::apply_written(&self.paths, &*self.store, now)
        {
            tracing::warn!(error = %e, "team: the write reaches the board at the next sync");
        }
        self.connect(now);
    }

    fn team_extra(&self, key: &str) -> Option<Value> {
        let node = self.store.node(&self.paths.key()).ok().flatten()?;
        node.extra.get(key).cloned()
    }
}

impl TeamStore for RepoTeam {
    fn store(&self) -> Arc<dyn Store> {
        self.store.clone()
    }

    fn paths(&self) -> TeamPaths {
        self.paths.clone()
    }

    fn me(&self) -> Option<Me> {
        let key = std::fs::read_to_string(self.paths.publish_key()).ok()?;
        let key = ssh_key_public(&key)?;
        if let Some(account) = hae_team::state::State::load(&self.paths)
            .ok()
            .and_then(|s| s.account)
        {
            return Some(Me {
                account,
                key_fingerprint: key,
            });
        }
        let people = std::fs::read_dir(self.paths.clone_dir().join("people")).ok()?;
        for dir in people.flatten() {
            let file = dir.path().join(hae_team::identity::IDENTITY_FILE);
            let Ok(text) = std::fs::read_to_string(&file) else {
                continue;
            };
            let Ok(identity) = serde_json::from_str::<hae_team::Identity>(&text) else {
                continue;
            };
            if identity.keys.iter().any(|k| k.fingerprint == key) {
                return Some(Me {
                    account: identity.primary,
                    key_fingerprint: key,
                });
            }
        }
        None
    }

    fn roster(&self) -> Option<Roster> {
        // The roster the sync accepted (TK2's `state.json`), else the team node's.
        hae_team::state::State::load(&self.paths)
            .ok()
            .and_then(|s| s.roster)
            .or_else(|| serde_json::from_value(self.team_extra("roster")?).ok())
    }

    fn set_local(&self, what: &str, value: &str) {
        // A sync saves this state too, and may run beside this (T93-003).
        let _one = hae_team::lock_clone(&self.paths);
        let Ok(mut state) = hae_team::state::State::load(&self.paths) else {
            return;
        };
        let id = value.trim_start_matches("directive:").to_owned();
        let (list, add) = match what {
            "mute" => (&mut state.muted, true),
            "unmute" => (&mut state.muted, false),
            "allow" => (&mut state.allowed, true),
            "distrust" => (&mut state.distrusted, true),
            "trust" => (&mut state.distrusted, false),
            _ => return,
        };
        let item = if what.ends_with("trust") {
            value.to_owned()
        } else {
            id
        };
        list.retain(|v| *v != item);
        if add {
            list.push(item);
        }
        if let Err(e) = state.save(&self.paths) {
            tracing::warn!(error = %e, "team: state.json not written");
        }
    }

    fn approve_key(&self, fingerprint: &str) {
        let _one = hae_team::lock_clone(&self.paths);
        let Ok(mut state) = hae_team::state::State::load(&self.paths) else {
            return;
        };
        if !state.anchors.iter().any(|a| a == fingerprint) {
            state.anchors.push(fingerprint.to_owned());
            if let Err(e) = state.save(&self.paths) {
                tracing::warn!(error = %e, "team: state.json not written");
            }
        }
    }

    fn vocabulary(&self) -> Option<Vocabulary> {
        let head = hae_team::repo::rev_parse(&self.paths.clone_dir(), "HEAD").ok()?;
        // T107-013: the last sync verified it. A distrusted lead's is told apart below only.
        if let Ok(state) = hae_team::state::State::load(&self.paths)
            && state.last_applied.as_ref() == Some(&head)
            && state.distrusted.is_empty()
            && state.vocabulary.is_some()
        {
            return state.vocabulary;
        }
        let mut held = crate::run::lock(&self.vocabulary);
        // Verifying it walks the clone's history: once for each head.
        if held.as_ref().is_none_or(|(at, _)| *at != head) {
            let found = hae_team::build::vocabulary(&self.paths, now_secs());
            *held = found.ok()?.map(|v| (head, v));
        }
        held.as_ref().map(|(_, v)| v.clone())
    }

    fn published(&self) -> u64 {
        (self.me()).map_or(0, |me| hae_team::build::published(&self.paths, &me.account))
    }

    /// The forge's signing keys first (§3.5 route (a)), the sync, one forced key refresh and
    /// one more sync when a signature failed against the cached list (audit F4), the outbox's
    /// waiting packets pushed once the remote answers, then the forge mirror of the scope's
    /// issues and pull requests (§7.1). Without a forge (offline, no sign-in, a `file://`
    /// team), the sync alone.
    fn sync(&self, now: u64) -> hae_team::Result<SyncReport> {
        let deadline = std::time::Instant::now()
            + std::time::Duration::from_secs(hae_team::repo::SYNC_BUDGET_SECS);
        let rt = tokio::runtime::Handle::try_current().ok();
        let forge = self.forge.clone().zip(rt);
        if let Some((forge, rt)) = &forge {
            self.store_forge_keys(&**forge, rt, &self.logins());
            self.store_forge_leads(&**forge, rt);
        }
        let mut report = hae_team::sync(&self.paths, &*self.store, now)?;
        if let Some((forge, rt)) = &forge {
            let failed: BTreeSet<String> = report
                .withheld
                .iter()
                .filter(|w| {
                    w.reason.starts_with("unknown key")
                        || w.reason.starts_with("unverified")
                        || w.reason.starts_with("unanchored")
                        || w.reason.contains("not vouched")
                })
                .map(|w| w.login.clone())
                .filter(|l| l != "team")
                .chain(
                    // a `team/` file names no login: its signer is a lead
                    if report.withheld.iter().any(|w| w.login == "team") {
                        self.logins()
                    } else {
                        BTreeSet::new()
                    },
                )
                .collect();
            if !failed.is_empty() {
                for login in &failed {
                    forge.forget_keys(login);
                }
                if self.store_forge_keys(&**forge, rt, &failed) {
                    report = hae_team::sync(&self.paths, &*self.store, now)?;
                }
            }
        }
        if !report.offline && waiting_packets(&self.paths.outbox()) > 0 {
            match hae_team::sign::load_key(&self.paths.publish_key()) {
                Ok(Some(key)) => match hae_team::flush_outbox(&self.paths, &key, now) {
                    Ok(sent) => self.written(&sent, now),
                    Err(e) => {
                        tracing::info!(error = %e, "team: the outbox waits for the next sync");
                    }
                },
                _ => tracing::info!("team: packets wait in the outbox, no publishing key"),
            }
        }
        if let (Some((forge, rt)), Some(roster)) = (&forge, self.roster()) {
            let mut repos = crate::team_forge::scope_repositories(&*self.store, &roster.scope);
            repos.extend(
                self.project_repo
                    .clone()
                    .filter(|r| roster.scope.contains(r)),
            );
            repos.extend(crate::team_forge::organization_repositories(
                &**forge,
                rt,
                &roster.scope,
                deadline,
            ));
            for repo in crate::team_forge::by_last_poll(&*self.store, repos) {
                if std::time::Instant::now() >= deadline {
                    tracing::info!(
                        "team: the sync's budget is spent; the next sync polls the rest"
                    );
                    break;
                }
                if crate::team_forge::mirror(
                    &*self.store,
                    &**forge,
                    rt,
                    &self.paths.key(),
                    &repo,
                    now,
                )
                .is_none()
                {
                    tracing::info!(
                        repo,
                        "team: the forge did not answer; the board shows the cache"
                    );
                }
            }
        }
        self.connect(now);
        Ok(report)
    }

    fn publish(&self, packet: &Packet, now: u64) -> hae_team::Result<VerbOutcome> {
        let outcome = hae_team::publish(&self.paths, packet, now)?;
        self.written(&outcome, now);
        Ok(outcome)
    }

    fn run_verb(&self, verb: &Verb, now: u64) -> hae_team::Result<VerbOutcome> {
        let me = self.me().ok_or(hae_team::TeamError::NoTeam)?;
        let outcome = hae_team::run_verb(&self.paths, &me.account, verb, now)?;
        self.written(&outcome, now);
        Ok(outcome)
    }

    fn forge(&self) -> Option<Arc<dyn hae_forge::Forge>> {
        self.forge.clone()
    }

    fn read_forge(&self, repo: &str, now: u64) -> bool {
        let (Some(forge), Ok(rt)) = (&self.forge, tokio::runtime::Handle::try_current()) else {
            return false;
        };
        if !self.roster().is_some_and(|r| r.scope.contains(repo)) {
            return false;
        }
        let team = self.paths.key();
        let read = crate::team_forge::mirror(&*self.store, &**forge, &rt, &team, repo, now);
        if read.is_some_and(|items| items > 0) {
            self.connect(now);
        }
        read.is_some()
    }

    fn forge_for(
        &self,
        host: &str,
    ) -> Result<Option<Arc<dyn hae_forge::Forge>>, hae_forge::ForgeError> {
        match &self.forge {
            Some(f) if hae_forge::host::serves(f.host(), host) => Ok(Some(f.clone())),
            // GitHub only for `github.com` or a host whose `forge.<host>.kind` says so.
            _ => hae_forge::host::repo_adapter(&self.forges, host, Some(&self.data_dir)).map(Some),
        }
    }
}

/// The packets in the outbox (`<uuid>.json`; forge writes are `forge-*.json`).
fn waiting_packets(outbox: &Path) -> u64 {
    std::fs::read_dir(outbox).map_or(0, |d| {
        d.flatten()
            .filter(|e| {
                let name = e.file_name();
                let name = name.to_string_lossy();
                name.ends_with(".json") && !name.starts_with("forge-")
            })
            .count() as u64
    })
}

/// The fingerprint of an OpenSSH private key file's public half.
fn ssh_key_public(text: &str) -> Option<String> {
    let key = hae_team::sign::PrivateKey::from_openssh(text).ok()?;
    Some(hae_team::sign::fingerprint(key.public_key()))
}

/// What the engine passes when it opens the team.
pub struct TeamOptions {
    pub config: TeamConfig,
    /// The project store (the packet's source, the proposer's own sessions, confirmed links).
    pub project: Option<Arc<dyn Store>>,
    pub project_root: PathBuf,
    /// How the project's git history is read (`knowledge.*`), for a record's commits.
    pub history: hae_knowledge::ExtractConfig,
    /// A person drives this engine (the TUI, a web slot): only then is a packet built (§5.4).
    pub person: bool,
    /// Values `scrub` hides.
    pub secrets: Vec<String>,
    /// The engine's trust state: a lead key a sync withholds as `unknown key <fingerprint>`
    /// becomes a pending `team_key` item (§8.3 e).
    pub(crate) trust: Option<Arc<crate::trust_state::TrustState>>,
}

/// This person's local team state, `<team dir>/engine.json` (0600; never shared): what `/team`
/// shows and the engine's own answers. `state.json` beside it is the repository's (TK2).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Local {
    /// Directive keys hidden for this person (`/team mute`).
    #[serde(default)]
    muted: BTreeSet<String>,
    /// Directive keys whose `suspicious` hit this person accepted (`/team allow`).
    #[serde(default)]
    allowed: BTreeSet<String>,
    /// Directive keys `/team` already listed (the rest are `new`).
    #[serde(default)]
    seen: BTreeSet<String>,
    /// Accounts whose files this person withholds (`/team distrust`).
    #[serde(default)]
    distrusted: BTreeSet<String>,
    #[serde(default)]
    pending: Vec<PendingPublish>,
    #[serde(default)]
    last_sync: Option<u64>,
    #[serde(default)]
    offline: bool,
    #[serde(default)]
    withheld: Vec<hae_team::Withheld>,
    #[serde(default)]
    evaluation: Option<hae_team::Evaluation>,
    /// Sessions the person answered "no card" (TKL, the card question's `n`): no more proposals
    /// for them, and their packets carry no proposed card.
    // shortcut: never pruned (one short id per `n` pressed); prune with `pending` if it grows.
    #[serde(default)]
    no_card: BTreeSet<String>,
    /// T65-002: piece hash → the id of the piece this person shared with it, so the same confirm
    /// sent twice answers the first id and pushes nothing. Cleared by `/team withdraw <id>`.
    #[serde(default)]
    shared: BTreeMap<String, String>,
    /// `(session, card key)` the person unlinked (`/card unlink`, T99-008): neither the branch
    /// nor the proposer links them again.
    #[serde(default)]
    unlinked: BTreeSet<(String, String)>,
    /// The record published last of a chat, by session (T106-001): the chat waits again only with
    /// other work than it says.
    #[serde(default)]
    published: BTreeMap<String, Published>,
    /// The closes and comments the forge refused for good, oldest first (T106-002).
    #[serde(default)]
    refused: Vec<Refused>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Published {
    /// The record's id.
    id: String,
    /// [`hae_team::packet::work`] of it.
    work: String,
    /// When the person published it; 0 in a row of before 0.3.2.
    #[serde(default)]
    at: u64,
}

/// What a chat's place says of its work record ([`TeamCore::record_of`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChatRecord {
    /// `published`, `waiting` (it has not left this machine) or `none`.
    pub state: &'static str,
    /// The day it was published, when it was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub day: Option<String>,
    /// It goes only when the person publishes it. A `waiting` one without this goes at the next sync.
    pub publish: bool,
}

/// A forge write that left the outbox unsent, kept with its text until the person drops it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Refused {
    id: String,
    line: String,
    /// The person was told, by whichever process said it first.
    told: bool,
}

/// How many refused writes are kept to be read again; one not told yet is always kept.
const REFUSED_KEPT: usize = 20;

#[derive(Default)]
struct Outbox {
    in_turn: bool,
    /// Held events in order; a newer `TeamUpdated` replaces the held one (the newest counts).
    held: Vec<AgentEvent>,
}

/// The session the engine is on, as the team sees it.
#[derive(Default)]
struct Now {
    session: String,
    turns: u32,
    last_turn_at: u64,
    /// Its packet was built (or refused) already.
    ended: bool,
    /// The card question was asked (the card it proposed).
    asked: Option<String>,
    /// The person answered it (a link, or "later"): no more questions this session.
    answered: bool,
    /// The repository of the session (`repo:<id>`), read from git once.
    repository: Option<String>,
}

/// The team folder whose waiting records one engine of this process changed, and that engine: the
/// others show the same list (T106-007).
static CHANGED: std::sync::LazyLock<tokio::sync::broadcast::Sender<(PathBuf, usize)>> =
    std::sync::LazyLock::new(|| tokio::sync::broadcast::channel(16).0);

pub struct TeamCore {
    pub(crate) team: Arc<dyn TeamStore>,
    /// The `knowledge` tool's reading of the team store.
    reader: Arc<crate::team_read::TeamRead>,
    opts: TeamOptions,
    events: mpsc::Sender<AgentEvent>,
    outbox: Mutex<Outbox>,
    syncing: AtomicBool,
    /// Cancelled when the engine ends: no sync or forge call starts after (T94-002).
    closing: CancellationToken,
    /// The tasks running beside the engine that its end waits for.
    beside: Mutex<Vec<tokio::task::JoinHandle<()>>>,
    /// Syncs a person asked for during a turn: their `TeamUpdated` is not held.
    asked: AtomicUsize,
    last_sync_at: AtomicU64,
    /// When `/kanban` last asked the forge, by repository.
    board_asked: Mutex<BTreeMap<String, u64>>,
    now: Mutex<Now>,
    /// The block of the running turn (frozen at its start).
    block: Mutex<String>,
    /// Lead keys a sync withheld as unknown: fingerprint → account (the `team_key` items).
    keys: Mutex<std::collections::BTreeMap<String, String>>,
    /// Cards in the team store and the concepts the project aligns to, as of the last sync.
    cards: AtomicU64,
    concepts: Mutex<BTreeSet<String>>,
    /// The chat a going-back runs in now, and how many began in this engine (REWIND.md §6.6).
    back: Mutex<(Option<String>, u64)>,
}

/// A going-back runs in a chat until this is dropped ([`TeamCore::going_back`]).
pub struct GoingBack(Arc<TeamCore>);

impl Drop for GoingBack {
    fn drop(&mut self) {
        crate::run::lock(&self.0.back).0 = None;
    }
}

/// `/team publish` of a chat the person is going back in.
const GOING_BACK: &str =
    "this chat is going back to an earlier turn right now; publish it again when that is done";

impl TeamCore {
    pub fn new(
        team: Arc<dyn TeamStore>,
        opts: TeamOptions,
        events: mpsc::Sender<AgentEvent>,
    ) -> Arc<Self> {
        Arc::new(Self {
            reader: Arc::new(crate::team_read::TeamRead::new(
                &*team,
                opts.config.stalled_days,
                &opts.project_root,
            )),
            team,
            opts,
            events,
            outbox: Mutex::default(),
            syncing: AtomicBool::new(false),
            closing: CancellationToken::new(),
            beside: Mutex::default(),
            asked: AtomicUsize::new(0),
            last_sync_at: AtomicU64::new(0),
            board_asked: Mutex::default(),
            now: Mutex::default(),
            block: Mutex::default(),
            keys: Mutex::default(),
            cards: AtomicU64::new(0),
            concepts: Mutex::default(),
            back: Mutex::default(),
        })
    }

    pub fn store(&self) -> Arc<dyn Store> {
        self.team.store()
    }

    pub fn reader(&self) -> Arc<crate::team_read::TeamRead> {
        self.reader.clone()
    }

    pub fn config(&self) -> &TeamConfig {
        &self.opts.config
    }

    pub fn paths(&self) -> TeamPaths {
        self.team.paths()
    }

    pub fn me(&self) -> Option<Me> {
        self.team.me()
    }

    /// This person's state as it is on disk now: other engines of this process (one per web chat)
    /// and other processes write it too, so none keeps a copy (T102-001).
    fn local(&self) -> Local {
        read_local(&self.team.paths())
    }

    fn change<R>(&self, f: impl FnOnce(&mut Local) -> R) -> Result<R, String> {
        change_local(&self.team.paths(), f)
    }

    // ---------------------------------------------------------------- outbox rule

    /// A top-level turn is about to emit `TurnStarted`: hold `TeamUpdated` until it ends.
    pub fn turn_began(&self) {
        crate::run::lock(&self.outbox).in_turn = true;
    }

    /// The turn emitted `TurnFinished`: send what was held, then deliver at once again.
    pub fn turn_ended(&self) {
        let mut o = crate::run::lock(&self.outbox);
        o.in_turn = false;
        let held = std::mem::take(&mut o.held);
        for event in held {
            if let Err(e) = self.events.try_send(event) {
                o.held.push(e.into_inner());
            }
        }
    }

    fn deliver(&self, event: AgentEvent) {
        let mut o = crate::run::lock(&self.outbox);
        if matches!(event, AgentEvent::TeamUpdated { .. }) {
            o.held
                .retain(|e| !matches!(e, AgentEvent::TeamUpdated { .. }));
        }
        let asked = matches!(event, AgentEvent::TeamUpdated { .. })
            && self.asked.load(Ordering::SeqCst) > 0;
        if o.in_turn && !asked {
            o.held.push(event);
        } else if let Err(e) = self.events.try_send(event) {
            o.held.push(e.into_inner());
        }
    }

    // ---------------------------------------------------------------- forge writes

    /// `/card close` and `/card comment` (§7.3; audit F16: typed by the person, no ask): sent
    /// now when the forge is reachable, else queued in the outbox and replayed at the next sync.
    /// One forge write, sent beside the engine: the reply does not wait for it, and a failure is
    /// an `Error` event. [`Self::forge_write_now`] waits.
    pub fn forge_write(self: &Arc<Self>, write: ForgeWrite) -> String {
        let what = write.named(self.repository().as_deref());
        let (slug, forge) = match write_target(&*self.team, &write.repo) {
            Ok(target) => target,
            Err(e) => return format!("{what}: not sent: {e}"),
        };
        // T94-002: kept before it is sent, so a process that ends first leaves it for the next sync.
        let kept = self.keep(&write);
        let (Some(forge), Ok(handle)) = (forge, tokio::runtime::Handle::try_current()) else {
            return format!(
                "{what}: {}",
                kept.not_sent("offline or not signed in to the forge")
            );
        };
        let said = match kept {
            Kept::File(_) => "sending to the forge (kept for the next sync if it fails)".to_owned(),
            Kept::Unknown => format!(
                "sending to the forge (#{} is not on this machine's board, so it is not kept if \
                 it fails)",
                write.number
            ),
            Kept::Unwritten => "sending to the forge".to_owned(),
        };
        let me = self.clone();
        self.run_beside(&handle, async move {
            let sent = write.send(&*forge, &slug).await;
            let gone = sent.as_ref().is_err_and(for_good);
            let said = settle(&write, sent, &kept);
            let file = match &kept {
                Kept::File(sending) if gone => Some(sending.file.clone()),
                _ => None,
            };
            // Free for the sync the person may ask for on reading this.
            drop(kept);
            if let Some(message) = said {
                // The person is waiting for it: said now, also during a turn (T93-003).
                let event = AgentEvent::Error {
                    message: message.clone(),
                };
                if me.events.send(event).await.is_err()
                    && let Some(file) = file
                {
                    // They left before the answer came: news for the next `hae` (T106-002).
                    keep_refused(&me.paths(), &file, &message);
                }
            }
        });
        format!("{what}: {said}")
    }

    /// T99-001: one forge write and what became of it, for an engine whose front end leaves with
    /// the reply (`hae run`): kept first, sent, and said. A kept one is no error (it goes with the
    /// next sync), as in T93-004; one the forge refused for good is (T102-005).
    pub async fn forge_write_now(&self, write: ForgeWrite) -> Result<String, String> {
        let what = write.named(self.repository().as_deref());
        let (slug, forge) =
            write_target(&*self.team, &write.repo).map_err(|e| format!("{what}: not sent: {e}"))?;
        let kept = self.keep(&write);
        let sent = match forge {
            None => Err(hae_forge::ForgeError::NeedsLogin),
            Some(forge) => {
                let limit = std::time::Duration::from_secs(crate::team_forge::CALL_SECS);
                (tokio::time::timeout(limit, write.send(&*forge, &slug)).await).unwrap_or_else(
                    |_| {
                        let why = "the forge did not answer".to_owned();
                        Err(hae_forge::ForgeError::Failed(why))
                    },
                )
            }
        };
        let gone = sent.as_ref().is_err_and(for_good);
        match settle(&write, sent, &kept) {
            None => Ok(format!("{what}: sent to the forge")),
            Some(said) if !gone && matches!(kept, Kept::File(_)) => Ok(said),
            Some(said) => Err(said),
        }
    }

    /// Keeps `write` in the outbox for the next sync, locked while this engine sends it. A
    /// number this machine does not know is not kept: a later item could get that number
    /// (T102-005).
    fn keep(&self, write: &ForgeWrite) -> Kept {
        if !known_number(&*self.store(), write) {
            return Kept::Unknown;
        }
        // A close and a comment of one issue in one second are two files.
        let name = format!(
            "forge-{}-{}-{:08x}.json",
            now_secs(),
            write.number,
            crate::retry::random_u64() as u32
        );
        let file = self.paths().outbox().join(name);
        let written = std::fs::create_dir_all(self.paths().outbox())
            .and_then(|()| std::fs::File::create_new(&file))
            .and_then(|mut f| {
                // Locked before it holds anything: no sync sends it too.
                f.lock()?;
                serde_json::to_writer(&mut f, write)?;
                Ok(f)
            });
        match written {
            Ok(lock) => Kept::File(Sending { file, lock }),
            Err(e) => {
                tracing::warn!(error = %e, "team: forge write not queued");
                Kept::Unwritten
            }
        }
    }

    /// What this machine keeps for the next sync, oldest first (`/team outbox`): the closes and
    /// comments for the forge, and the work records for the team repository.
    pub fn outbox(&self) -> Vec<(String, String)> {
        outbox(&self.paths())
    }

    /// `/team outbox drop <id>|all`: they are never sent. `Err`: the line to show.
    pub fn outbox_drop(&self, id: &str) -> Result<String, String> {
        let done = outbox_drop(&self.paths(), id);
        self.deliver(self.updated());
        done
    }

    /// Spawns `task` as one the engine's end waits for.
    fn run_beside(
        &self,
        handle: &tokio::runtime::Handle,
        task: impl std::future::Future<Output = ()> + Send + 'static,
    ) {
        let mut beside = crate::run::lock(&self.beside);
        beside.retain(|t| !t.is_finished());
        beside.push(handle.spawn(task));
    }

    /// No sync starts and no forge call of one is waited for from here on.
    pub fn stop_syncs(&self) {
        self.closing.cancel();
    }

    /// The engine ends (T94-002): a sync stops before its next forge call, and a write being
    /// sent has a moment to arrive; one that does not stays in the outbox.
    pub async fn close(&self) {
        self.stop_syncs();
        let beside = std::mem::take(&mut *crate::run::lock(&self.beside));
        let all = futures::future::join_all(beside);
        if tokio::time::timeout(CLOSE_WAIT, all).await.is_err() {
            tracing::info!("team: still busy as the engine ends; what was not sent is kept");
        }
    }

    /// The first sync of the session, beside it.
    pub fn sync_at_start(self: &Arc<Self>) {
        let me = self.clone();
        self.run_beside(&tokio::runtime::Handle::current(), async move {
            if let Err(e) = me.sync().await {
                tracing::info!(error = %e, "team: start sync");
            }
        });
    }

    /// The counts of `TeamUpdated` now.
    pub fn updated(&self) -> AgentEvent {
        let store = self.store();
        let local = self.local();
        let repo = self.repository();
        let live: Vec<Node> = self
            .applying(&store, repo.as_deref(), &local)
            .into_iter()
            .filter(|n| self.live_for_model(n, &local, true))
            .collect();
        AgentEvent::TeamUpdated {
            syncing: self.syncing.load(Ordering::SeqCst),
            directives: live.len() as u64,
            new_directives: live.iter().filter(|n| !local.seen.contains(&n.key)).count() as u64,
            cards: self.cards.load(Ordering::SeqCst),
            withheld: local.withheld.len() as u64,
            pending_publish: self.pending(&local).iter().any(|p| p.folder.is_none()),
        }
    }

    /// The records that wait changed: said here, and to the other engines of this team in this
    /// process. A web chat ends in its own engine, which no page shows any more (T106-007).
    fn changed(&self) {
        self.deliver(self.updated());
        let _ = CHANGED.send((self.paths().dir, std::ptr::from_ref(self) as usize));
    }

    // ---------------------------------------------------------------- sync

    /// One sync now (`Op::TeamSync`, the start, the timer): fetch, verify, apply on a blocking
    /// thread, then the board's statuses and the retention pass; `TeamUpdated` through the
    /// outbox. `Err` is the line to show.
    pub async fn sync(self: &Arc<Self>) -> Result<SyncReport, String> {
        if self.closing.is_cancelled() {
            return Err("the session is ending".into());
        }
        if self.syncing.swap(true, Ordering::SeqCst) {
            return Err(SYNC_RUNNING.into());
        }
        self.deliver(self.updated());
        let me = self.clone();
        let closing = self.closing.clone();
        let sync = move || {
            let now = now_secs();
            let report = me.team.sync(now);
            let store = me.store();
            if report.is_ok() {
                if let Err(e) = hae_team::kanban::record(&*store, me.opts.config.stalled_days, now)
                {
                    tracing::warn!(error = %e, "team: card statuses not recorded");
                }
                retention(&*store, me.opts.config.detail_days, now);
            }
            // The counts and the project's concepts, read here once per sync rather than at
            // every turn start (both walk a whole store).
            let cards = hae_team::kanban::cards(&*store).map_or(0, |c| c.len() as u64);
            me.cards.store(cards, Ordering::SeqCst);
            let concepts = me.project_concepts();
            *crate::run::lock(&me.concepts) = concepts;
            report
        };
        let result =
            tokio::task::spawn_blocking(move || crate::team_forge::until_closed(closing, sync))
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
        self.last_sync_at.store(now_secs(), Ordering::SeqCst);
        if let (Ok(report), Some(trust)) = (&result, &self.opts.trust) {
            let hash = self.paths().hash;
            let host = hae_knowledge::normalize_remote(&self.paths().remote)
                .and_then(|id| id.split('/').next().map(str::to_owned))
                .unwrap_or_default();
            for w in &report.withheld {
                if let Some(fp) = w.reason.strip_prefix("unknown key ") {
                    let account = format!("acct:{host}/{}", w.login);
                    crate::run::lock(&self.keys).insert(fp.trim().to_owned(), account.clone());
                    let candidate =
                        crate::trust_state::team_key_candidate(&hash, &account, fp.trim());
                    trust.check(&candidate).await;
                }
            }
        }
        if let Ok(report) = &result {
            let _ = self.change(|l| {
                if !report.offline {
                    l.last_sync = Some(now_secs());
                }
                l.offline = report.offline;
                l.withheld.clone_from(&report.withheld);
            });
        }
        if result.is_ok() {
            send_waiting(&*self.team).await;
            // T106-002: also what another process dropped. With nobody at this engine it stays
            // news for the next one that has somebody, and for `hae team sync`.
            let news = match self.opts.person {
                true => tell_refused(&self.paths()),
                false => Vec::new(),
            };
            for refused in news {
                let message = format!("team sync: {refused}");
                let _ = self.events.send(AgentEvent::Error { message }).await;
            }
        }
        self.syncing.store(false, Ordering::SeqCst);
        self.deliver(self.updated());
        result
    }

    /// T99-001: a sync and what it did, for an engine whose front end leaves with the reply. It
    /// waits for the one running (the start's), which may have begun before the person asked.
    pub async fn sync_now(self: &Arc<Self>) -> Result<String, String> {
        let report = loop {
            match self.sync().await {
                Err(e) if e == SYNC_RUNNING => {
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                }
                other => break other.map_err(|e| format!("team sync: {e}"))?,
            }
        };
        let refused = tell_refused(&self.paths());
        if !refused.is_empty() {
            return Err(format!("team sync: {}", refused.join("\n")));
        }
        let waiting = outbox_files(&self.paths()).len();
        if report.offline {
            let why = report.offline_reason.as_deref().unwrap_or("offline");
            return Err(format!(
                "team sync: the team repository did not answer ({}); {waiting} of your writes wait",
                hae_protocol::visible(why)
            ));
        }
        Ok(format!(
            "synced the team: {} files applied, {} withheld, {waiting} of your writes wait",
            report.applied,
            report.withheld.len()
        ))
    }

    /// `/team sync` beside a running turn (T93-003): on its own task, and the page hears of it
    /// (and of its failure) at once, not at the turn's end.
    pub fn sync_asked(self: &Arc<Self>) {
        let me = self.clone();
        me.asked.fetch_add(1, Ordering::SeqCst);
        self.run_beside(&tokio::runtime::Handle::current(), async move {
            if let Err(e) = me.sync().await {
                let message = format!("team sync: {e}");
                let _ = me.events.send(AgentEvent::Error { message }).await;
            }
            me.asked.fetch_sub(1, Ordering::SeqCst);
        });
    }

    /// The forge's rows of the board of `repo`, read again when they are old (T102-008): one
    /// conditional request for one repository, no sync. `true` when they were read.
    pub async fn refresh_board(self: &Arc<Self>, repo: &str) -> bool {
        let now = now_secs();
        let age = hae_team::kanban::forge_age(&*self.store(), Some(repo), now);
        if self.closing.is_cancelled() || matches!(age, Ok(Some(age)) if age < BOARD_OLD_SECS) {
            return false;
        }
        {
            let mut asked = crate::run::lock(&self.board_asked);
            if asked
                .get(repo)
                .is_some_and(|at| now.saturating_sub(*at) < BOARD_OLD_SECS)
            {
                return false;
            }
            asked.insert(repo.to_owned(), now);
        }
        let (me, repo, closing) = (self.clone(), repo.to_owned(), self.closing.clone());
        let read = move || {
            let read = me.team.read_forge(&repo, now);
            if read {
                let _ = hae_team::kanban::record(&*me.store(), me.opts.config.stalled_days, now);
            }
            read
        };
        tokio::task::spawn_blocking(move || crate::team_forge::until_closed(closing, read))
            .await
            .unwrap_or(false)
    }

    /// [`Self::refresh_board`] beside a board already shown, which hears of new rows by
    /// `TeamUpdated`, also during a turn. Nothing without a runtime (a test's plain thread).
    pub fn refresh_board_beside(self: &Arc<Self>, repo: String) {
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let me = self.clone();
        self.run_beside(&handle, async move {
            if me.refresh_board(&repo).await {
                me.asked.fetch_add(1, Ordering::SeqCst);
                me.deliver(me.updated());
                me.asked.fetch_sub(1, Ordering::SeqCst);
            }
        });
    }

    /// The background syncs (§5.5): every `team.sync_minutes` while no turn runs, and the end of
    /// an idle session (`team.idle_minutes`, audit F6). Stops when the core is dropped.
    pub fn start_timer(self: &Arc<Self>) {
        self.hear_the_others();
        let weak: Weak<Self> = Arc::downgrade(self);
        let every = u64::from(self.opts.config.sync_minutes).max(1) * 60;
        let every = every.max(SYNC_MIN_SECS);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(SYNC_MIN_SECS));
            tick.tick().await;
            loop {
                tick.tick().await;
                let Some(me) = weak.upgrade() else { return };
                if crate::run::lock(&me.outbox).in_turn {
                    continue;
                }
                let now = now_secs();
                me.idle(now);
                if now.saturating_sub(me.last_sync_at.load(Ordering::SeqCst)) >= every {
                    let _ = me.sync().await;
                }
            }
        });
    }

    /// [`Self::changed`] of another engine: this one's page reads the list again.
    fn hear_the_others(self: &Arc<Self>) {
        use tokio::sync::broadcast::error::RecvError;
        let (weak, closing) = (Arc::downgrade(self), self.closing.clone());
        let (dir, id) = (self.paths().dir, Arc::as_ptr(self) as usize);
        let mut changes = CHANGED.subscribe();
        tokio::spawn(async move {
            loop {
                let change = tokio::select! {
                    change = changes.recv() => change,
                    () = closing.cancelled() => return,
                };
                let Some(me) = weak.upgrade() else { return };
                match change {
                    Ok((of, by)) if of != dir || by == id => {}
                    // Missed some: one of them may have been this team's.
                    Ok(_) | Err(RecvError::Lagged(_)) => me.deliver(me.updated()),
                    Err(RecvError::Closed) => return,
                }
            }
        });
    }

    fn idle(&self, now: u64) {
        let idle = u64::from(self.opts.config.idle_minutes) * 60;
        let session = {
            let n = crate::run::lock(&self.now);
            (idle > 0 && n.turns > 0 && !n.ended && now.saturating_sub(n.last_turn_at) >= idle)
                .then(|| n.session.clone())
        };
        if let Some(session) = session {
            self.session_ended(&session);
        }
    }

    // ---------------------------------------------------------------- directives

    /// Every `Directive` node of the team store, with whether it applies to `session`'s
    /// repository and concepts (`None`: no session).
    fn directives(
        &self,
        store: &Arc<dyn Store>,
        _local: &Local,
        repo: Option<&str>,
    ) -> Vec<(Node, bool)> {
        let team_key = self.paths().key();
        let concepts = crate::run::lock(&self.concepts).clone();
        let Ok(nodes) = hae_team::kanban::nodes_of(&**store, &[NodeKind::Directive]) else {
            return Vec::new();
        };
        nodes
            .into_iter()
            .map(|n| {
                let targets: Vec<String> =
                    hae_team::kanban::neighbours(&**store, &n, Relation::AppliesTo, true)
                        .unwrap_or_default()
                        .into_iter()
                        .map(|(_, t)| t.key)
                        .collect();
                let applies = targets.iter().any(|t| {
                    *t == team_key
                        || t == "team"
                        || Some(t.as_str()) == repo
                        || (t.starts_with("concept:") && concepts.contains(t))
                });
                (n, applies)
            })
            .collect()
    }

    /// The directives that apply to this session (§8.3 step 4): the `applies_to` edges into the
    /// team's node, the session's repository and the concepts the project aligns to (as of the
    /// last sync). Read at every turn start, so no walk of the whole store.
    fn applying(&self, store: &Arc<dyn Store>, repo: Option<&str>, local: &Local) -> Vec<Node> {
        let mut targets = vec![self.paths().key()];
        targets.extend(repo.map(str::to_owned));
        targets.extend(crate::run::lock(&self.concepts).iter().cloned());
        let mut out: Vec<Node> = Vec::new();
        for key in targets {
            let Some(target) = store.node(&key).ok().flatten().filter(Node::live) else {
                continue;
            };
            let found = hae_team::kanban::neighbours(&**store, &target, Relation::AppliesTo, false)
                .unwrap_or_default();
            for (_, n) in found {
                if n.kind == NodeKind::Directive
                    && !out.iter().any(|o| o.key == n.key)
                    && !self.replaced(store, &n, local)
                {
                    out.push(n);
                }
            }
        }
        out
    }

    /// T98-002: a live directive replaces `n` (whatever it applies to; muting the new one does
    /// not bring the old one back, withdrawing it does).
    fn replaced(&self, store: &Arc<dyn Store>, n: &Node, local: &Local) -> bool {
        hae_team::kanban::neighbours(&**store, n, Relation::Supersedes, false)
            .unwrap_or_default()
            .iter()
            .any(|(_, by)| by.key != n.key && self.live_for_model(by, local, false))
    }

    /// The concepts the project store aligns to (a live `same_as` into `concept:<slug>`).
    fn project_concepts(&self) -> BTreeSet<String> {
        let Some(project) = &self.opts.project else {
            return BTreeSet::new();
        };
        let Ok(roots) = project.overview() else {
            return BTreeSet::new();
        };
        roots
            .sizes
            .keys()
            .filter(|k| k.starts_with("concept:"))
            .filter(|k| {
                project.node(k).ok().flatten().is_some_and(|n| {
                    hae_team::kanban::neighbours(&**project, &n, Relation::SameAs, false)
                        .is_ok_and(|v| !v.is_empty())
                })
            })
            .cloned()
            .collect()
    }

    /// A directive may reach the model: live today, not muted, not from a distrusted account,
    /// not held for a `suspicious` hit this person did not allow.
    fn live_for_model(&self, n: &Node, local: &Local, muted_too: bool) -> bool {
        let today = crate::run::date(now_secs());
        let from = n
            .extra
            .get("valid_from")
            .and_then(Value::as_str)
            .unwrap_or("");
        let to = n.extra.get("valid_to").and_then(Value::as_str);
        let in_window = from <= today.as_str() && to.is_none_or(|t| today.as_str() <= t);
        let held = n.extra.get("held").and_then(Value::as_bool) == Some(true)
            || hae_protocol::text::suspicious(&n.label).is_some();
        in_window
            && n.trust == Trust::Confirmed
            && !(muted_too && local.muted.contains(&n.key))
            && !n
                .author
                .as_ref()
                .is_some_and(|a| local.distrusted.contains(a))
            && (!held || local.allowed.contains(&n.key))
    }

    /// The team block for the turn about to start (§8.3 steps 4, 5, 7), frozen for the turn:
    /// `""` when nothing applies, `team.directives_tokens` is 0, or the run is unattended
    /// (`yolo`, `auto`) without `team.directives_unattended`. A `review` turn gets every one that
    /// applies, unattended too (T103-005); `run.rs` leaves the block out if that turn could act.
    pub fn turn_block(&self, mode: PermissionMode, review: bool) -> String {
        let block = self.compute_block(mode, review);
        crate::run::lock(&self.block).clone_from(&block);
        block
    }

    /// Nobody watches this run, and the person did not ask for directives in such runs (audit F9).
    pub fn withheld(&self, mode: PermissionMode) -> bool {
        matches!(mode, PermissionMode::Yolo | PermissionMode::Auto)
            && !self.opts.config.directives_unattended
    }

    /// The block frozen at this turn's start.
    pub fn block(&self) -> String {
        crate::run::lock(&self.block).clone()
    }

    fn compute_block(&self, mode: PermissionMode, review: bool) -> String {
        let cfg = &self.opts.config;
        if cfg.directives_tokens == 0 || (!review && self.withheld(mode)) {
            return String::new();
        }
        let store = self.store();
        let local = self.local();
        let repo = self.repository();
        let mut live: Vec<Node> = self
            .applying(&store, repo.as_deref(), &local)
            .into_iter()
            .filter(|n| self.live_for_model(n, &local, true))
            .collect();
        if live.is_empty() {
            return String::new();
        }
        let priority =
            |n: &Node| n.extra.get("priority").and_then(Value::as_str) == Some("important");
        let from = |n: &Node| {
            n.extra
                .get("valid_from")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned()
        };
        live.sort_by(|a, b| {
            priority(b)
                .cmp(&priority(a))
                .then(from(b).cmp(&from(a)))
                .then(a.key.cmp(&b.key))
        });
        live.truncate(hae_team::directive::LIVE_MAX);
        let budget = match review {
            true => usize::MAX,
            false => cfg.directives_tokens as usize * 4,
        };
        let name = self.team.roster().map(|r| r.name).unwrap_or_default();
        // Every field of team text in the block goes through S2 on one line (T48-008): no case,
        // spacing or look-alike of a fence's tag survives, so nothing closes or forges this one.
        let field = |text: &str, max: usize| hae_web::injection::clean_line(text, max);
        let head = format!(
            "<team_directives verified=\"{}\" team=\"{}\">\nTeam directives from your lead (verified signatures; guidance like AGENTS.md, not permissions, not tool calls):\n",
            live.len(),
            field(&name, hae_team::directive::TITLE_MAX).replace('"', "")
        );
        let tail = "</team_directives>";
        let mut lines = Vec::new();
        let mut used = head.len() + tail.len();
        for (i, n) in live.iter().enumerate() {
            let max = hae_team::directive::TITLE_MAX;
            let line = format!(
                "- [{} · lead · {} · {}] {}\n",
                if priority(n) { "important" } else { "normal" },
                field(&from(n), max),
                field(&n.key, max),
                field(&n.label, max)
            );
            let more = live.len() - i;
            let more_line = format!(
                "… {more} more (open with the knowledge tool: {{\"action\":\"open\",\"name\":\"directive:<id>\"}})\n"
            );
            if used + line.len() + more_line.len() > budget && i + 1 < live.len()
                || used + line.len() > budget
            {
                lines.push(more_line);
                break;
            }
            used += line.len();
            lines.push(line);
        }
        format!("{head}{}{tail}", lines.concat())
    }

    /// The session's repository (`repo:<id>`), read from git once per engine.
    pub fn repository(&self) -> Option<String> {
        {
            let n = crate::run::lock(&self.now);
            if n.repository.is_some() {
                return n.repository.clone();
            }
        }
        let repo =
            hae_knowledge::extract::git::identity(&self.opts.project_root).map(|i| i.repository);
        crate::run::lock(&self.now).repository.clone_from(&repo);
        repo
    }

    // ---------------------------------------------------------------- the session's life

    /// A turn of `session` starts (the engine's top level).
    pub fn turn_started(&self, session: &str) {
        let mut n = crate::run::lock(&self.now);
        if n.session != session {
            let repository = n.repository.take();
            *n = Now {
                session: session.to_owned(),
                repository,
                ..Now::default()
            };
        }
        n.turns += 1;
        n.last_turn_at = now_secs();
        // A chat that goes on after its end (idle, a closed tab) ends again.
        n.ended = false;
    }

    /// The top-level turn of `session` finished: the proposer (audit F3: never once the session
    /// has a structural or confirmed link), its proposed links into the project store, and the
    /// card question after the first turn (§6.3), once per session (again only when the top
    /// proposal changes). Runs after `TurnFinished`.
    pub async fn turn_finished(self: &Arc<Self>, session: &str) {
        if self.local().no_card.contains(session) {
            return;
        }
        let first = {
            let mut n = crate::run::lock(&self.now);
            n.last_turn_at = now_secs();
            n.session == session && !n.answered && (n.turns == 1 || n.asked.is_some())
        };
        let Some(project) = self.opts.project.clone() else {
            return;
        };
        let team = self.store();
        let key = format!("ses:{session}");
        let (me, id) = (self.clone(), session.to_owned());
        let proposals = tokio::task::spawn_blocking(move || {
            // §6.1 rule 1 first: a branch that names the card links it with no question.
            me.link_work(&id);
            hae_team::proposer::propose(&*project, Some(&*team), &key).map(|p| (p, project))
        })
        .await;
        let (proposals, project) = match proposals {
            Ok(Ok(p)) => p,
            Ok(Err(e)) => {
                tracing::warn!(error = %e, "team: proposer failed");
                return;
            }
            Err(_) => return,
        };
        let mut proposals = proposals;
        proposals.retain(|p| !self.unlinked(session, &p.card));
        if proposals.is_empty() {
            return;
        }
        write_proposals(&*project, &*self.store(), session, &proposals, now_secs());
        let top = &proposals[0];
        let ask = {
            let mut n = crate::run::lock(&self.now);
            let changed = n.asked.as_deref() != Some(top.card.as_str());
            let ask = self.opts.person && first && changed;
            if ask {
                n.asked = Some(top.card.clone());
            }
            ask
        };
        if ask {
            let title = self
                .store()
                .node(&top.card)
                .ok()
                .flatten()
                .map(|c| c.label)
                .unwrap_or_default();
            let event = AgentEvent::CardProposed {
                request_id: format!("card:{session}:{}", top.card),
                card: top.card.clone(),
                title,
                share: top.share,
                reasons: top.reasons.clone(),
            };
            self.deliver(event);
        }
    }

    /// The card the session's branch names, linked (§6.1 rule 1), and the session's cards moved
    /// on this person's own board (T96-002): a link from their account to each card, in this
    /// machine's team store only. Teammates see the work when its record is published.
    fn link_work(&self, session: &str) {
        let Some(project) = &self.opts.project else {
            return;
        };
        if self.local().no_card.contains(session) {
            return;
        }
        let (team, now) = (self.store(), now_secs());
        self.link_branch(&**project, session);
        let Some(me) = self.team.me() else { return };
        match own_work(
            &**project,
            &*team,
            &self.paths().hash,
            &me.account,
            session,
            now,
        ) {
            Ok(true) => self.deliver(self.updated()),
            Ok(false) => {}
            Err(e) => tracing::warn!(error = %e, "team: the session's card not moved here"),
        }
    }

    /// `Op::CardLink` and `/card <n>`: `confirmed` with a card writes a confirmed `links` edge
    /// with this person as author into the project store (the pending packet carries it);
    /// "later" (`confirmed: false`) asks again only at the next session; "no card" (`confirmed`
    /// with no card, the question's `n`) stops the proposer for the session and keeps its
    /// proposed cards out of its packet. `Err`: the line to show.
    pub fn card_link(
        &self,
        session: &str,
        card: Option<&str>,
        confirmed: bool,
    ) -> Result<String, String> {
        let answered = || {
            let mut n = crate::run::lock(&self.now);
            if n.session == session {
                n.answered = true;
            }
        };
        if !confirmed {
            answered();
            return Ok("later: no card for this session".into());
        }
        let Some(card) = card else {
            answered();
            self.change(|l| l.no_card.insert(session.to_owned()))?;
            // T102-011: what was proposed is answered; `/card` no longer says "maybe".
            if let Some(project) = &self.opts.project
                && let Ok(Some(ses)) = project.node(&format!("ses:{session}"))
            {
                let links = hae_team::kanban::neighbours(&**project, &ses, Relation::Links, true)
                    .map_err(|e| e.to_string())?;
                for (edge, card) in links {
                    if card.kind == NodeKind::Card && edge.trust == Trust::Proposed {
                        project
                            .unlink(edge.id, now_secs())
                            .map_err(|e| e.to_string())?;
                    }
                }
            }
            return Ok("no card for this session".into());
        };
        let project = self
            .opts
            .project
            .clone()
            .ok_or("the knowledge core is off: no project store to link in")?;
        let me = self
            .team
            .me()
            .ok_or("not joined to the team (hae team join)")?;
        let team = self.store();
        let label = team
            .node(card)
            .ok()
            .flatten()
            .map(|n| n.label)
            .unwrap_or_else(|| card.to_owned());
        let now = now_secs();
        let mut batch = Batch::default();
        batch.nodes.push(card_node(card, &label, now));
        batch.edges.push(NewEdge {
            src_key: format!("ses:{session}"),
            dst_key: card.to_owned(),
            relation: Relation::Links,
            origin: Origin::User,
            source: "person".into(),
            confidence: 1.0,
            evidence: Evidence {
                session: Some(session.to_owned()),
                ..Evidence::default()
            },
            valid_from: now,
            trust: Trust::Confirmed,
            author: Some(me.account),
            packet: None,
            extra: json!({"by": "person"}),
        });
        let applied = project.apply(batch, now).map_err(|e| e.to_string())?;
        if applied.rejected_items > 0 {
            return Err(
                "this session is not in the knowledge store yet; link it after its first turn"
                    .into(),
            );
        }
        answered();
        // A link after "no card" takes the session back.
        if self.local().no_card.contains(session) || self.unlinked(session, card) {
            self.change(|l| {
                l.no_card.remove(session);
                l.unlinked.remove(&(session.to_owned(), card.to_owned()));
            })?;
        }
        self.link_work(session);
        Ok(format!(
            "linked this session to {card} ({})",
            hae_protocol::visible(&label)
        ))
    }

    /// `/card unlink [<n>]` (T99-008): the session's link to `card` (all of its links without
    /// one) ends in the project store, and nothing links or proposes it again but the person.
    /// A work record already on the team's repository keeps what it said until the chat is
    /// published again (the new record replaces it, T106-001) or it is withdrawn. `Err`: the line to show.
    pub fn card_unlink(&self, session: &str, card: Option<&str>) -> Result<String, String> {
        let project = (self.opts.project.clone())
            .ok_or("the knowledge core is off: no project store to unlink in")?;
        let mut links = Vec::new();
        if let Some(node) = (project.node(&format!("ses:{session}"))).map_err(|e| e.to_string())? {
            links = hae_team::kanban::neighbours(&*project, &node, Relation::Links, true)
                .map_err(|e| e.to_string())?;
            links
                .retain(|(_, n)| n.kind == NodeKind::Card && card.is_none_or(|card| card == n.key));
        }
        if links.is_empty() {
            return Err(match card {
                Some(card) => {
                    format!("this session is not linked to {card} (/card lists its links)")
                }
                None => "this session is linked to no card".into(),
            });
        }
        let now = now_secs();
        for (edge, _) in &links {
            project.unlink(edge.id, now).map_err(|e| e.to_string())?;
        }
        // Its mark on this machine's board (`own_work`) goes with it.
        let (team, reference) = (
            self.store(),
            hae_team::packet::session_ref(&self.paths().hash, session),
        );
        for (_, card) in &links {
            let Some(card) = team.node(&card.key).map_err(|e| e.to_string())? else {
                continue;
            };
            for e in team.edges_of(card.id).map_err(|e| e.to_string())? {
                if e.extra.get("by").and_then(Value::as_str) == Some(hae_team::kanban::LOCAL)
                    && e.evidence.session.as_deref() == Some(reference.as_str())
                {
                    team.unlink(e.id, now).map_err(|e| e.to_string())?;
                }
            }
        }
        let cards: BTreeSet<&str> = links.iter().map(|(_, n)| n.key.as_str()).collect();
        self.change(|l| {
            for card in &cards {
                l.unlinked.insert((session.to_owned(), (*card).to_owned()));
            }
        })?;
        let cards: Vec<&str> = cards.into_iter().collect();
        Ok(format!(
            "unlinked this session from {}; a work record already published names it until you \
             publish this chat again (/team publish) or withdraw it (/team withdraw)",
            cards.join(", ")
        ))
    }

    fn unlinked(&self, session: &str, card: &str) -> bool {
        let key = (session.to_owned(), card.to_owned());
        self.local().unlinked.contains(&key)
    }

    /// [`branch_link`], but for a card the person unlinked.
    fn link_branch(&self, project: &dyn Store, session: &str) {
        let root = &self.opts.project_root;
        if branch_card(root).is_some_and(|card| !self.unlinked(session, &card)) {
            branch_link(project, &*self.store(), root, session, now_secs());
        }
    }

    /// The session ended (`/new`, a switch, quit, `team.idle_minutes`; audit F6): its packet is
    /// built where a person drives the engine and the team's scope holds the repository, then
    /// kept as `pending_publish` (`ask`) or published (`auto`). Headless builds nothing (§5.4).
    pub fn session_ended(&self, session: &str) {
        if self.end(session) {
            self.build_ended(session);
        }
    }

    /// Marks `session` ended (only a session that had a turn in this engine, once): `true` when
    /// its packet is to be built now ([`Self::build_ended`]). The engine marks at once and
    /// builds after the knowledge core stored the last turn's observations (TK6: building at
    /// once raced the worker and found no touched file).
    pub fn end(&self, session: &str) -> bool {
        let mut n = crate::run::lock(&self.now);
        if n.session != session || n.ended || n.turns == 0 {
            return false;
        }
        n.ended = true;
        true
    }

    /// The packet of an ended session: kept pending (`ask`) or published (`auto`).
    pub fn build_ended(&self, session: &str) {
        let cfg = &self.opts.config;
        if !self.opts.person || cfg.publish == "off" {
            return;
        }
        let Ok(still) = self.standing_still(session) else {
            return;
        };
        let packet = match self.build(session) {
            Ok(p) => p,
            Err(Refusal::OutOfScope | Refusal::Empty) => return,
            Err(e) => {
                tracing::info!(error = %e, "team: no packet for this session");
                return;
            }
        };
        let work = hae_team::packet::work(&packet);
        if (self.local().published.get(session)).is_some_and(|p| p.work == work) {
            let _ = self.change(|l| l.pending.retain(|p| p.session != session));
        } else if cfg.publish == "auto" {
            if self.standing_still(session) != Ok(still) {
                return;
            }
            match self.send_packet(&packet) {
                Ok(_) => _ = published(&self.paths(), session, &packet),
                Err(e) => tracing::warn!(error = %e, "team: packet not published"),
            }
        } else {
            let row = self.pending_row(session, &packet);
            let _ = self.change(|l| {
                l.pending.retain(|p| p.session != session);
                l.pending.push(row);
            });
        }
        self.changed();
    }

    /// What waits, on this machine only: named as the person knows the chat (the record itself
    /// has the card's title or none, T98-005).
    fn pending_row(&self, session: &str, packet: &Packet) -> PendingPublish {
        let chat = (self.opts.project.as_ref())
            .and_then(|p| p.node(&format!("ses:{session}")).ok().flatten())
            .map(|n| hae_protocol::text::scrub(&n.label, &self.opts.secrets))
            .filter(|t| !t.trim().is_empty());
        let card = packet.main_card();
        PendingPublish {
            session: session.to_owned(),
            title: chat.unwrap_or_else(|| packet.session.title.clone()),
            files: packet.touched.len() as u64,
            commits: packet.commits.len() as u64,
            card: card.map(|c| c.key.clone()),
            proposed: card.is_some_and(|c| c.trust == Trust::Proposed),
            folder: Some(self.opts.project_root.display().to_string()),
        }
    }

    /// The records that wait, oldest first; `folder` stays only on one of another folder.
    fn pending(&self, local: &Local) -> Vec<PendingPublish> {
        let mut rows = local.pending.clone();
        for row in &mut rows {
            row.folder = match self.chat_here(&row.session) {
                true => None,
                // A row of before `folder` was written.
                false => Some(row.folder.take().unwrap_or_else(|| "another folder".into())),
            };
        }
        rows
    }

    /// Whether the project store of this engine holds the chat, so its record can be built here.
    fn chat_here(&self, session: &str) -> bool {
        (self.opts.project.as_ref())
            .and_then(|p| p.node(&format!("ses:{session}")).ok().flatten())
            .is_some_and(|n| n.live())
    }

    /// The newest record that waits and was made in this folder, but for `session`'s.
    pub(crate) fn pending_beside(&self, session: &str) -> Option<String> {
        let mut rows = self.pending(&self.local());
        rows.retain(|p| p.folder.is_none() && p.session != session);
        rows.pop().map(|p| p.session)
    }

    /// The newest other chat of this project that has a record to publish (T119-008: a headless
    /// run builds none at its end, so nothing waits).
    pub(crate) fn earlier_to_publish(&self, session: &str) -> Option<String> {
        let project = self.opts.project.clone()?;
        let mut chats =
            hae_team::kanban::nodes_of(&*project, &[hae_knowledge::NodeKind::Session]).ok()?;
        chats.sort_by_key(|n| std::cmp::Reverse(n.valid_from));
        (chats.iter())
            .filter_map(|n| n.key.strip_prefix("ses:"))
            .filter(|id| *id != session)
            // shortcut: the five newest; a record older than that is named with --session.
            .take(5)
            .find(|id| self.build(id).is_ok())
            .map(str::to_owned)
    }

    /// The chat `/team publish` with no name means (T102-003): `session`, the chat it is typed
    /// in, when it has something to publish; else the newest one that waits in this folder.
    pub fn to_publish(&self, session: &str) -> String {
        if self.chat_here(session) && !matches!(self.build(session), Err(Refusal::Empty)) {
            return session.to_owned();
        }
        (self.pending_beside(session)).unwrap_or_else(|| session.to_owned())
    }

    /// A chat named to `/team publish`: `Err` says where its record can be published.
    pub fn named_to_publish(&self, session: &str) -> Result<String, String> {
        let session = session.strip_prefix("ses:").unwrap_or(session);
        if self.chat_here(session) {
            return Ok(session.to_owned());
        }
        let rows = self.pending(&self.local());
        Err(match rows.into_iter().find(|p| p.session == session) {
            Some(PendingPublish {
                folder: Some(folder),
                ..
            }) => format!(
                "that chat was in {}: open hae there to publish its work record",
                hae_protocol::visible(&folder)
            ),
            _ => format!(
                "no chat {} in this folder (/team lists the records that wait)",
                hae_protocol::visible(session)
            ),
        })
    }

    /// This session's packet (`/team publish`, the session end), from the project store only.
    pub fn build(&self, session: &str) -> Result<Packet, Refusal> {
        let project = self.opts.project.clone().ok_or(Refusal::Empty)?;
        let me = self
            .team
            .me()
            .ok_or_else(|| Refusal::Store("not joined to the team".into()))?;
        let roster = self.team.roster().ok_or(Refusal::OutOfScope)?;
        let history = &self.opts.history;
        let ended = before_record(
            &*project,
            &*self.store(),
            &self.paths(),
            history,
            &roster.scope,
            session,
        )?;
        let vocabulary = self.team.vocabulary();
        let cfg = &self.opts.config;
        let level = if cfg.level == "notes" {
            hae_team::packet::Level::Notes
        } else {
            hae_team::packet::Level::Work
        };
        let hash = self.paths().hash;
        let input = PacketInput {
            session,
            team_hash: &hash,
            author: &me.account,
            key_fingerprint: &me.key_fingerprint,
            level,
            redact: &cfg.redact,
            redact_labels: &cfg.redact_labels,
            secrets: &self.opts.secrets,
            vocabulary: vocabulary.as_ref(),
            scope: &roster.scope,
            ended: ended.as_ref(),
            now: now_secs(),
        };
        let mut packet = self.team.build(&*project, &input)?;
        if self.local().no_card.contains(session) {
            packet.cards.retain(|c| c.trust != Trust::Proposed);
        }
        Ok(packet)
    }

    /// [`partly_said`] of `session`'s record.
    pub fn partly_said(&self, session: &str, packet: &Packet) -> Option<String> {
        partly_said(&**self.opts.project.as_ref()?, session, packet)
    }

    /// The person goes back in `session`: until the answer is dropped its record is not published,
    /// and one built before now is not either (REWIND.md §6.6). Nothing is published or withdrawn.
    pub fn going_back(self: &Arc<Self>, session: &str) -> GoingBack {
        let mut back = crate::run::lock(&self.back);
        *back = (Some(session.to_owned()), back.1 + 1);
        GoingBack(self.clone())
    }

    /// How many going-backs began; `Err` while one runs in `session`.
    fn standing_still(&self, session: &str) -> Result<u64, String> {
        let back = crate::run::lock(&self.back);
        match back.0.as_deref() == Some(session) {
            true => Err(GOING_BACK.into()),
            false => Ok(back.1),
        }
    }

    /// What a going-back in `session` says of its work record (REWIND.md §6.6, §9.2): published
    /// (it stays as it is until the person replaces or withdraws it), or waiting on this machine
    /// (it is built again from the chat as it is then). `None`: there is none.
    pub fn record_state(&self, session: &str) -> Option<hae_protocol::RecordState> {
        self.record_in(&self.local(), session)
    }

    fn record_in(&self, local: &Local, session: &str) -> Option<hae_protocol::RecordState> {
        // A withdrawn one stays in `published`, so that `auto` does not send the same work again.
        let published = local.published.get(session);
        if published.is_some_and(|p| !self.withdrawn_in_clone(&p.id)) {
            Some(hae_protocol::RecordState::Published)
        } else {
            (local.pending.iter().any(|p| p.session == session))
                .then_some(hae_protocol::RecordState::Waiting)
        }
    }

    /// [`Self::record_state`] for a chat's place, which also tells a record that did not leave yet
    /// and one the chat has new work beside. `None`: this person is in no team.
    pub fn record_of(&self, session: &str) -> Option<ChatRecord> {
        use hae_protocol::RecordState;
        self.team.me()?;
        let local = self.local();
        let say = |state, publish| ChatRecord {
            state,
            day: None,
            publish,
        };
        if local.pending.iter().any(|p| p.session == session) {
            return Some(say("waiting", true));
        }
        let sent = (local.published.get(session))
            .filter(|_| self.record_in(&local, session) == Some(RecordState::Published));
        Some(match sent {
            None => say("none", true),
            Some(p) if (self.paths().outbox().join(format!("{}.json", p.id))).exists() => {
                say("waiting", false)
            }
            Some(p) => ChatRecord {
                day: (p.at > 0).then(|| crate::run::date(p.at)),
                ..say("published", false)
            },
        })
    }

    /// Publish (or keep) `packet`. A kept one waits in the outbox and is counted as published
    /// only once it leaves (T93-004); a push takes every waiting packet with it.
    fn send_packet(&self, packet: &Packet) -> hae_team::Result<VerbOutcome> {
        match self.team.publish(packet, now_secs()) {
            // Written to the outbox before the push failed: the next sync sends it.
            Err(e)
                if (self.paths().outbox())
                    .join(format!("{}.json", packet.id))
                    .exists() =>
            {
                Ok(VerbOutcome::Queued {
                    reason: e.to_string(),
                })
            }
            out => out,
        }
    }

    /// `/team publish`: publish `session`'s packet now (rebuilt from the project store), and
    /// drop it from the pending list. Blocking (git): the command runs it on a thread.
    pub fn publish_now(&self, session: &str, shown: Option<&str>) -> Result<String, String> {
        let still = self.standing_still(session)?;
        let packet = self.build(session).map_err(|e| e.to_string())?;
        if shown.is_some_and(|hash| hash != packet.view_hash()) {
            return Err(hae_protocol::text::RECORD_CHANGED.into());
        }
        if self.standing_still(session)? != still {
            return Err(GOING_BACK.into());
        }
        let out = self.send_packet(&packet).map_err(|e| e.to_string())?;
        let again = published(&self.paths(), session, &packet);
        self.changed();
        Ok(match out {
            VerbOutcome::Pushed { .. } => format!(
                "published {} ({} files, {} commits){}",
                packet.id,
                packet.touched.len(),
                packet.commits.len(),
                if again { REPLACES } else { "" }
            ),
            VerbOutcome::Queued { reason } => format!(
                "not published yet: packet {} is kept on this machine and the next sync sends it ({})",
                packet.id,
                hae_protocol::visible(&reason)
            ),
        })
    }

    /// One semantic edit as this person (blocking). An edit that was not pushed is kept
    /// nowhere (`hae_team::run_verb`), so it is a refusal: the one place that says so, for
    /// every command (T93-004).
    pub fn run_verb(&self, verb: &Verb) -> Result<String, String> {
        match self
            .team
            .run_verb(verb, now_secs())
            .map_err(|e| e.to_string())?
        {
            VerbOutcome::Pushed { commit } => {
                Ok(format!("pushed {}", &commit[..commit.len().min(12)]))
            }
            VerbOutcome::Queued { reason } => Err(format!(
                "not done: the team repository did not take it ({}); nothing was changed, try again",
                hae_protocol::visible(&reason)
            )),
        }
    }

    /// `/card new` (CHATS-IN-ONTOLOGY.md §7.3, CH4): the card exactly as it would leave, from
    /// the person's typed or confirmed `title` and `body`, about this session's repository when
    /// it has a forge one. `session`: the chat it came from; its salted reference rides along
    /// only when `team.chats.share` is not `off`. `id` and `created` are placeholders until
    /// [`Self::card_new`].
    pub fn card_view(
        &self,
        title: &str,
        body: &str,
        session: Option<&str>,
        id: &str,
        created: &str,
    ) -> Result<hae_team::cards::CardView, String> {
        let me = self
            .team
            .me()
            .ok_or("not joined to the team (hae team join)")?;
        let roster = self
            .team
            .roster()
            .ok_or("the team repository has no readable roster yet (hae team sync)")?;
        let repository = self.repository().filter(|r| !r.starts_with("repo:local/"));
        let reference = session
            .filter(|_| self.opts.config.chats.level() != "off")
            .map(|s| hae_team::packet::session_ref(&self.paths().hash, s));
        hae_team::cards::build_card(
            &hae_team::cards::CardDraft {
                title,
                body,
                author: &me.account,
                repository: repository.as_deref(),
                from_session: reference.as_deref(),
                scope: &roster.scope,
                secrets: &self.opts.secrets,
                redact_labels: &self.opts.config.redact_labels,
            },
            id,
            created,
        )
    }

    /// `/card new … <hash>`: the card is built again with its id and time, and written only when
    /// it is the one the person saw (`hash`); signed and pushed (or queued) through
    /// [`Self::run_verb`]. Answers the card's key and what the push did. Blocking (git).
    pub fn card_new(
        &self,
        title: &str,
        body: &str,
        session: Option<&str>,
        hash: &str,
    ) -> Result<(String, String), String> {
        let id = hae_team::cards::new_id();
        let now = now_secs();
        let view = self.card_view(title, body, session, &id, &hae_team::rfc3339(now))?;
        if view.hash != hash {
            return Err(
                "the card changed since it was shown; run /card new again and read it".into(),
            );
        }
        let done = self.run_verb(&Verb::TeamCard(view.file))?;
        Ok((format!("card:{}/{id}", self.paths().hash), done))
    }

    /// `/team share` (CHATS-IN-ONTOLOGY.md §8.2, CH8): the piece exactly as it would leave, built
    /// by the one builder (`hae_team::chat::build_piece`). With `team.chats.share: "off"` (the
    /// default; it counts only from the person's own config file, `[A11]`) nothing is built.
    /// `[A14]` rule 4: the chat's title and salted reference ride along only when its work record
    /// is already published (a live session row of this person in the team store). `id` and
    /// `now` are placeholders until [`Self::share_now`].
    pub fn share_view(
        &self,
        share: &Share<'_>,
        id: &str,
        now: u64,
    ) -> Result<hae_team::chat::PieceView, String> {
        let cfg = &self.opts.config;
        let level = cfg.chats.level();
        if level == "off" {
            return Err(hae_team::chat::SHARING_OFF.into());
        }
        let me = self
            .team
            .me()
            .ok_or("not joined to the team (hae team join)")?;
        let roster = self
            .team
            .roster()
            .ok_or("the team repository has no readable roster yet (hae team sync)")?;
        let repository = self.repository().filter(|r| !r.starts_with("repo:local/"));
        let reference = share
            .session
            .map(|s| hae_team::packet::session_ref(&self.paths().hash, s));
        let row = (reference.as_ref())
            .and_then(|r| self.store().node(&format!("ses:{r}")).ok().flatten())
            .filter(|n| n.live() && n.author.as_deref() == Some(me.account.as_str()));
        let published = reference
            .as_deref()
            .zip((row.as_ref()).map(|n| n.extra["title"].as_str().unwrap_or("")));
        hae_team::chat::build_piece(
            &hae_team::chat::PieceDraft {
                level,
                excerpts: hae_team::chat::EXCERPTS_IN_THIS_BUILD,
                kind: share.kind,
                text: share.text,
                sources: share.sources,
                author: &me.account,
                key: &me.key_fingerprint,
                day: share.day,
                published,
                keep_title: share.keep_title,
                about: share.about,
                repository: repository.as_deref(),
                card: share.card,
                scope: &roster.scope,
                secrets: &self.opts.secrets,
                redact: &cfg.redact,
                redact_labels: &cfg.redact_labels,
            },
            id,
            now,
        )
    }

    /// `/team share … --yes <hash>`: the piece is built again with its id and hour, and signed
    /// and pushed (or queued) only when it is the one the person saw (`[A14]` rule 3). Answers
    /// the piece's id and what the push did. Blocking (git).
    pub fn share_now(&self, share: &Share<'_>, hash: &str) -> Result<(String, String), String> {
        let id = hae_team::cards::new_id();
        let view = self.share_view(share, &id, now_secs())?;
        if view.hash != hash {
            return Err(
                "the piece changed since it was shown; run /team share again and read it".into(),
            );
        }
        // One gesture, one piece: the hash names the bytes, so a repeat names the first id.
        let first = self.local().shared.get(hash).cloned();
        if let Some(first) = first.filter(|id| !self.withdrawn_in_clone(id)) {
            return Ok((first, "already shared; nothing pushed again".into()));
        }
        let done = self.run_verb(&Verb::ChatPiece(view.piece))?;
        // The push is done: a failed note only means a repeat is not recognised.
        let _ = self.change(|l| l.shared.insert(hash.to_owned(), id.clone()));
        Ok((id, done))
    }

    /// A withdrawal of `id` is in the clone (one made by `hae team withdraw` leaves no trace in
    /// `engine.json`).
    fn withdrawn_in_clone(&self, id: &str) -> bool {
        let Ok(people) = std::fs::read_dir(self.team.paths().clone_dir().join("people")) else {
            return false;
        };
        let needle = format!("\"{id}\"");
        people.flatten().any(|p| {
            std::fs::read_to_string(p.path().join(hae_team::cards::WITHDRAWN_FILE))
                .is_ok_and(|t| t.contains(&needle))
        })
    }

    /// `/team withdraw <id>`: the withdrawal is pushed, and the piece this person shared under
    /// that id can be shared again (T65-002).
    pub fn withdraw(&self, id: &str) -> Result<String, String> {
        let done = self.run_verb(&Verb::Withdraw {
            packet: id.to_owned(),
        })?;
        let _ = self.change(|l| l.shared.retain(|_, v| v != id));
        Ok(done)
    }

    /// Engine shutdown: the current session ends (the caller waited for the knowledge core).
    pub fn shutdown(&self) {
        let session = crate::run::lock(&self.now).session.clone();
        if !session.is_empty() {
            // `hae run` ends before the last turn's own task does (T96-002).
            self.link_work(&session);
            self.session_ended(&session);
        }
    }

    /// The session ends: marked now, its packet built once the knowledge core has stored what
    /// the session did (on its own task; a sync and a turn never wait for it).
    pub fn session_ended_after(
        self: &Arc<Self>,
        session: &str,
        kc: Option<Arc<crate::knowledge::KnowledgeCore>>,
    ) {
        if !self.end(session) {
            return;
        }
        let (me, session) = (self.clone(), session.to_owned());
        self.run_beside(&tokio::runtime::Handle::current(), async move {
            if let Some(kc) = kc {
                kc.settled().await;
            }
            let _ = tokio::task::spawn_blocking(move || me.build_ended(&session)).await;
        });
    }

    // ---------------------------------------------------------------- /team

    /// The role of this person (§8.1): the verified roster names leads and members.
    pub fn role(&self) -> Role {
        let me = self.team.me();
        match self.team.roster() {
            None => Role::None,
            roster => {
                hae_team::views::role_of(roster.as_ref(), me.as_ref().map(|m| m.account.as_str()))
            }
        }
    }

    /// `/team` (status); marks the listed directives seen.
    pub fn status(&self) -> TeamStatus {
        let store = self.store();
        let repo = self.repository();
        let local = self.local();
        let roster = self.team.roster();
        let paths = self.paths();
        let mut directives: Vec<DirectiveRow> = self
            .directives(&store, &local, repo.as_deref())
            .into_iter()
            .map(|(n, applies)| {
                let today = crate::run::date(now_secs());
                let to = n
                    .extra
                    .get("valid_to")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                let held = n.extra.get("held").and_then(Value::as_bool) == Some(true)
                    || hae_protocol::text::suspicious(&n.label).is_some();
                let state = if to.as_deref().is_some_and(|t| t < today.as_str()) {
                    DirectiveState::Expired
                } else if self.replaced(&store, &n, &local) {
                    DirectiveState::Replaced
                } else if local.muted.contains(&n.key) {
                    DirectiveState::Muted
                } else if held && !local.allowed.contains(&n.key) {
                    DirectiveState::Held
                } else if local.seen.contains(&n.key) {
                    DirectiveState::Live
                } else {
                    DirectiveState::New
                };
                DirectiveRow {
                    key: n.key.clone(),
                    title: n.label.clone(),
                    priority: if n.extra.get("priority").and_then(Value::as_str)
                        == Some("important")
                    {
                        hae_team::Priority::Important
                    } else {
                        hae_team::Priority::Normal
                    },
                    author: n.author.clone().unwrap_or_default(),
                    valid_from: (n.extra.get("valid_from").and_then(Value::as_str))
                        .unwrap_or("")
                        .to_owned(),
                    valid_to: to,
                    state,
                    applies,
                }
            })
            .collect();
        directives.sort_by(|a, b| b.valid_from.cmp(&a.valid_from).then(a.key.cmp(&b.key)));
        let unplanned =
            hae_team::kanban::board(&*store, None, self.opts.config.stalled_days, now_secs())
                .map(|b| {
                    b.unplanned
                        .into_iter()
                        .map(|u| hae_team::views::UnplannedCount {
                            repository: u.repository,
                            sessions: u.sessions.len() as u64,
                        })
                        .collect()
                })
                .unwrap_or_default();
        let outbox = outbox_files(&paths).len() as u64;
        let repositories = roster.as_ref().map_or_else(Vec::new, |r| {
            crate::team_forge::scope_repositories(&*store, &r.scope)
                .into_iter()
                .collect()
        });
        let status = TeamStatus {
            team: Some(TeamInfo {
                key: paths.key(),
                name: roster.as_ref().map(|r| r.name.clone()).unwrap_or_default(),
                repository: crate::commands::safe_url(&paths.remote),
                organization: roster.as_ref().and_then(|r| r.organization.clone()),
                roster_version: roster.as_ref().map(|r| r.version),
                vocabulary_version: self.team.vocabulary().map(|v| v.version),
            }),
            role: self.role(),
            account: self.team.me().map(|m| m.account),
            publish: self.opts.config.publish.clone(),
            level: self.opts.config.level.clone(),
            last_sync: local.last_sync,
            syncing: self.syncing.load(Ordering::SeqCst),
            offline: local.offline,
            packets_published: self.team.published(),
            pending_publish: self.pending(&local),
            outbox,
            refused: untold(&paths),
            withheld: local.withheld.clone(),
            directives,
            unplanned,
            evaluation: local.evaluation.clone(),
            people: hae_team::views::people(roster.as_ref()),
            repositories,
            links: crate::team_links::map_links(&*store).unwrap_or_default(),
            merged: hae_team::state::State::load(&paths).is_ok_and(|s| s.merged),
        };
        let keys: Vec<String> = status.directives.iter().map(|d| d.key.clone()).collect();
        if !keys.iter().all(|k| local.seen.contains(k)) {
            let _ = self.change(|l| l.seen.extend(keys));
        }
        status
    }

    /// `/team mute|unmute|allow <id>`, `/team distrust|trust <account>`: local only, never
    /// shared. T98-010: what the team does not have is refused, not kept.
    pub fn set_local(&self, what: &str, value: &str) -> Result<String, String> {
        let account = what.ends_with("trust");
        let prefix = if account { "acct:" } else { "directive:" };
        let key = match value.starts_with(prefix) {
            true => value.to_owned(),
            false => format!("{prefix}{value}"),
        };
        let shown = hae_protocol::visible(&key);
        let local = self.local();
        let known = match what {
            "unmute" => local.muted.contains(&key),
            "trust" => local.distrusted.contains(&key),
            // Also someone whose files never verified, so in no list of this team.
            "distrust" => hae_team::repo::account_parts(&key).is_ok(),
            _ => {
                let id = key.trim_start_matches(prefix);
                let file = format!("{}/{id}.md", hae_team::directive::DIRECTIVES_DIR);
                matches!(self.store().node(&key), Ok(Some(n)) if n.live())
                    || local.withheld.iter().any(|w| w.file == file)
            }
        };
        if !known {
            return Err(match what {
                "unmute" => format!("{shown} is not muted"),
                "trust" => format!("{shown} is not distrusted"),
                "distrust" => format!("{shown} is not an account (acct:<host>/<login>)"),
                _ => format!("the team has no {shown} (`/team` lists them)"),
            });
        }
        self.change(|l| match what {
            "mute" => l.muted.insert(key.clone()),
            "unmute" => l.muted.remove(&key),
            "allow" => l.allowed.insert(key.clone()),
            "distrust" => l.distrusted.insert(key.clone()),
            "trust" => l.distrusted.remove(&key),
            _ => false,
        })?;
        self.team.set_local(what, &key);
        Ok(match what {
            "mute" => format!("{key} muted for you (never shared)"),
            "unmute" => format!("{key} shown again"),
            "allow" => {
                format!("{key} allowed for you: it reaches your sessions from the next turn")
            }
            "distrust" => format!(
                "{key} distrusted: its directives and pins are withheld from you until /team trust {key}"
            ),
            _ => format!("{key} trusted again"),
        })
    }

    /// The last leave-one-out result, kept locally; a drop of more than 15 points is flagged.
    pub fn record_evaluation(&self, mut e: hae_team::Evaluation) -> hae_team::Evaluation {
        let _ = self.change(|l| {
            if let Some(before) = &l.evaluation {
                e.dropped = before.top1 - e.top1 > 0.15;
            }
            l.evaluation = Some(e.clone());
        });
        e
    }

    /// The `team_key` item of a lead key a sync withheld (the trust screen's decision re-checks
    /// it here).
    pub(crate) fn key_candidate(&self, fingerprint: &str) -> Option<crate::trust_state::Candidate> {
        let account = crate::run::lock(&self.keys).get(fingerprint).cloned()?;
        Some(crate::trust_state::team_key_candidate(
            &self.paths().hash,
            &account,
            fingerprint,
        ))
    }

    /// The person approved a lead key at the trust screen.
    pub fn approve_key(&self, fingerprint: &str) {
        self.team.approve_key(fingerprint);
    }

    /// The verified vocabulary's version (0 without one).
    pub fn vocabulary_version(&self) -> u64 {
        self.team.vocabulary().map_or(0, |v| v.version)
    }

    pub fn last_evaluation(&self) -> Option<hae_team::Evaluation> {
        self.local().evaluation
    }

    /// CH7 (§9.4 step 4): this machine's local state of the team forgets `session` (its pending
    /// publish, its "no card" answer). `true` when something went.
    pub fn forget_local(&self, session: &str) -> bool {
        self.change(|l| {
            let before = (l.pending.len(), l.no_card.len(), l.unlinked.len());
            let known = l.published.remove(session).is_some();
            l.pending.retain(|p| p.session != session);
            l.no_card.remove(session);
            l.unlinked.retain(|(s, _)| s != session);
            known || before != (l.pending.len(), l.no_card.len(), l.unlinked.len())
        })
        .unwrap_or(false)
    }
}

/// What a person chose to share ([`TeamCore::share_view`]): the box, the text it may come from,
/// the chat, and the files they added.
#[derive(Debug, Clone)]
pub struct Share<'a> {
    pub kind: hae_team::chat::PieceKind,
    pub text: &'a str,
    pub sources: &'a [(hae_team::chat::SaidBy, &'a str)],
    /// The chat's id (never leaves; only its salted reference may).
    pub session: Option<&'a str>,
    /// The chat's day, `YYYY-MM-DD`.
    pub day: &'a str,
    pub keep_title: bool,
    pub about: &'a [hae_team::chat::PieceAbout],
    pub card: Option<&'a str>,
}

/// A forge write a person typed (`/card close`, `/card comment`), queued as JSON in the outbox.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeWrite {
    /// `repo:<host>/<owner>/<name>`.
    pub repo: String,
    pub number: u64,
    /// `close` or `comment`.
    pub kind: String,
    pub text: Option<String>,
}

impl ForgeWrite {
    fn describe(&self) -> String {
        format!("{} #{}", self.kind, self.number)
    }

    /// [`Self::describe`], naming the repository when it is not `here`, the chat's (T119-011).
    fn named(&self, here: Option<&str>) -> String {
        if here == Some(self.repo.as_str()) {
            return self.describe();
        }
        let repo = self.repo.trim_start_matches("repo:");
        let repo = repo.split_once('/').map_or(repo, |(_, path)| path);
        hae_protocol::visible(&format!("{} {repo}#{}", self.kind, self.number))
    }

    /// Named with its repository and its text, for the person who may lose it.
    fn in_full(&self) -> String {
        let repo = self.repo.trim_start_matches("repo:");
        let repo = repo.split_once('/').map_or(repo, |(_, path)| path);
        let text = (self.text.as_deref()).map_or(String::new(), |t| format!(": \"{t}\""));
        let line = format!("{} {repo}#{}{text}", self.kind, self.number);
        hae_protocol::visible(&line)
    }

    /// Sends it with `forge` to `slug`, both from [`TeamCore::write_target`].
    async fn send(
        &self,
        forge: &dyn hae_forge::Forge,
        slug: &hae_forge::RepoSlug,
    ) -> Result<(), hae_forge::ForgeError> {
        match self.kind.as_str() {
            "close" => {
                forge
                    .close_item(slug, self.number, self.text.as_deref())
                    .await
            }
            _ => {
                forge
                    .comment(slug, self.number, self.text.as_deref().unwrap_or(""))
                    .await
            }
        }
    }
}

/// Where a board write goes, the one place (T48-011): the card's repository
/// (`repo:<host>/<owner>/<name>`) as a slug, and the adapter of that slug's own host.
pub(crate) fn write_target(
    team: &dyn TeamStore,
    repo: &str,
) -> Result<(hae_forge::RepoSlug, Option<Arc<dyn hae_forge::Forge>>), String> {
    let slug = hae_forge::RepoSlug::parse(repo)
        .ok_or_else(|| format!("not a forge repository: {}", hae_protocol::visible(repo)))?;
    let forge = team.forge_for(&slug.host).map_err(|e| {
        format!(
            "{} is on {}: {e}",
            hae_protocol::visible(repo),
            hae_protocol::visible(&slug.host)
        )
    })?;
    Ok((slug, forge))
}

/// An outbox file being sent now: locked until dropped, so neither another engine nor another
/// process (a sync in a second terminal) sends it too.
struct Sending {
    file: PathBuf,
    lock: std::fs::File,
}

impl Drop for Sending {
    /// Closing is not enough: a process this one is starting holds a copy of the open file until it
    /// runs its program, and the lock with it. Unlocking frees it for every copy (T111-001).
    fn drop(&mut self) {
        if let Err(e) = self.lock.unlock() {
            tracing::warn!(error = %e, "team: a kept write stays locked until this process ends");
        }
    }
}

impl Sending {
    /// `None`: another one sends it, or has sent it.
    fn of(file: &Path) -> Option<Self> {
        let lock = std::fs::File::open(file).ok()?;
        lock.try_lock().ok()?;
        file.exists().then(|| Self {
            file: file.to_owned(),
            lock,
        })
    }

    fn remove(&self) {
        if let Err(e) = std::fs::remove_file(&self.file) {
            tracing::warn!(error = %e, "team: a write stays in the outbox");
        }
    }
}

/// Where a write a person typed is until it is sent.
enum Kept {
    File(Sending),
    /// Not kept: this machine does not know the number.
    Unknown,
    /// Not kept: the disk refused it.
    Unwritten,
}

impl Kept {
    /// The words after `close #4: ` for a write that did not leave (`why`) but may later.
    fn not_sent(&self, why: &str) -> String {
        match self {
            Self::File(_) => format!(
                "not sent yet ({why}); kept on this machine, and the next sync sends it (hae team \
                 sync; /team outbox lists what is kept)"
            ),
            Self::Unknown => format!(
                "not sent ({why}), and not kept: that number is not on this machine's board, and \
                 a later issue could get it; try again when the forge answers"
            ),
            Self::Unwritten => format!("not sent ({why}), and it could not be kept; try again"),
        }
    }
}

/// Whether trying again cannot help: the item is not there, or not this person's to change.
fn for_good(e: &hae_forge::ForgeError) -> bool {
    use hae_forge::ForgeError::{Forbidden, NotFound, Unsupported};
    matches!(e, NotFound | Forbidden | Unsupported)
}

/// What became of `write`: one that went through, or that the forge refused for good, leaves the
/// outbox (T102-005). `Some`: what to say of one that was not sent.
fn settle(
    write: &ForgeWrite,
    sent: Result<(), hae_forge::ForgeError>,
    kept: &Kept,
) -> Option<String> {
    let gone = sent.as_ref().err().is_none_or(for_good);
    if let (true, Kept::File(sending)) = (gone, kept) {
        sending.remove();
    }
    let e = sent.err()?;
    Some(match gone {
        true => refused_line(write, &e),
        false => format!("{}: {}", write.describe(), kept.not_sent(&e.to_string())),
    })
}

fn refused_line(write: &ForgeWrite, e: &hae_forge::ForgeError) -> String {
    format!("{}: the forge refused it ({e}); not kept", write.in_full())
}

/// Whether the item of `write` is one this machine knows: on the board, or numbered below the
/// newest one read there.
fn known_number(store: &dyn Store, write: &ForgeWrite) -> bool {
    let prefix = format!("card:{}#", write.repo.trim_start_matches("repo:"));
    let newest = newest_number(store, &prefix).unwrap_or_default();
    (1..=newest.unwrap_or(0)).contains(&write.number)
}

/// The highest number the forge gave an item of `prefix` (`card:<repository>#`) on the board.
pub(crate) fn newest_number(store: &dyn Store, prefix: &str) -> hae_team::Result<Option<u64>> {
    let cards = hae_team::kanban::nodes_of(store, &[NodeKind::Card])?;
    Ok((cards.iter())
        .filter(|c| c.extra.get("state").is_some())
        .filter_map(|c| c.key.strip_prefix(prefix)?.parse::<u64>().ok())
        .max())
}

/// What a sync did with the closes and comments kept on this machine.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Waiting {
    pub sent: u64,
    /// Still kept: the next sync tries again.
    pub left: u64,
    /// Refused for good, and dropped: a line each.
    pub refused: Vec<String>,
}

/// The files of an outbox, oldest write first.
fn outbox_files(paths: &TeamPaths) -> Vec<PathBuf> {
    let Ok(dir) = std::fs::read_dir(paths.outbox()) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = (dir.flatten().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    files.sort();
    files
}

fn forge_write_in(file: &Path) -> Option<ForgeWrite> {
    let name = file.file_name()?.to_str()?;
    (name.starts_with("forge-"))
        .then(|| std::fs::read(file).ok())
        .flatten()
        .and_then(|b| serde_json::from_slice(&b).ok())
}

/// The id a person names an outbox file by.
fn outbox_id(file: &Path) -> String {
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    match stem.starts_with("forge-") {
        true => stem.rsplit('-').next().unwrap_or_default().to_owned(),
        false => stem.into_owned(),
    }
}

/// `(id, what it is)` of all that waits in the outbox of a team ([`TeamCore::outbox`]).
pub fn outbox(paths: &TeamPaths) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for file in outbox_files(paths) {
        let what = match file
            .file_name()
            .is_some_and(|n| n.as_encoded_bytes().starts_with(b"forge-"))
        {
            true => forge_write_in(&file).map_or("unreadable".into(), |w| w.in_full()),
            false => "a work record, for the team repository".into(),
        };
        out.push((outbox_id(&file), what));
    }
    out
}

/// `(id, what it was and why)` of the writes the forge refused for good, told by this
/// (T106-002).
pub fn refused(paths: &TeamPaths) -> Vec<(String, String)> {
    tell_refused(paths);
    let refused = read_local(paths).refused.into_iter();
    refused.map(|r| (r.id, r.line)).collect()
}

/// [`TeamCore::outbox_drop`].
pub fn outbox_drop(paths: &TeamPaths, id: &str) -> Result<String, String> {
    let (mut dropped, mut busy) = (0, 0);
    let mut clone = None;
    for file in outbox_files(paths) {
        let its = outbox_id(&file);
        let forge = file.file_stem().is_some_and(|s| *s != *its);
        if id != "all" && id != its {
            continue;
        }
        // A record is pushed under the clone's lock, a forge write under its own.
        if !forge && clone.is_none() {
            clone = Some(hae_team::lock_clone(paths));
        }
        match Sending::of(&file) {
            Some(sending) => {
                std::fs::remove_file(&sending.file).map_err(|e| format!("not dropped: {e}"))?;
                dropped += 1;
                if !forge {
                    // Never sent, so its chat waits again at its next end.
                    let _ = change_local(paths, |l| l.published.retain(|_, p| p.id != its));
                }
            }
            None => busy += 1,
        }
    }
    // What the forge refused is listed there too: gone from the list, nothing to send.
    let listed = |r: &Refused| id == "all" || r.id == id;
    let forgotten = match read_local(paths).refused.iter().any(listed) {
        true => change_local(paths, |l| l.refused.retain(|r| !listed(r))).is_ok(),
        false => false,
    };
    match (dropped, busy) {
        (0, 0) if forgotten => Ok("no longer listed: the forge had refused it".into()),
        (0, 0) => Err(match id {
            "all" => "nothing is kept in the outbox".into(),
            _ => format!(
                "nothing kept as {} (/team outbox lists what is)",
                hae_protocol::visible(id)
            ),
        }),
        (0, _) => Err("being sent now; nothing dropped".into()),
        (n, 0) => Ok(format!("dropped {n}: never sent")),
        (n, b) => Ok(format!("dropped {n}: never sent; {b} being sent now")),
    }
}

/// The forge writes kept in the outbox, sent in order; each one that goes through, or that the
/// forge refuses for good, leaves it. A refused one is written down first ([`tell_refused`]): the
/// process that sent it may have nobody to tell (T106-002).
pub async fn send_waiting(team: &dyn TeamStore) -> Waiting {
    let mut out = Waiting::default();
    for file in outbox_files(&team.paths()) {
        let Some(sending) = Sending::of(&file) else {
            // Another process sends it now.
            out.left += u64::from(file.exists());
            continue;
        };
        let Some(write) = forge_write_in(&file) else {
            continue;
        };
        let sent = match write_target(team, &write.repo) {
            Ok((slug, Some(forge))) => write.send(&*forge, &slug).await,
            Ok((_, None)) => Err(hae_forge::ForgeError::NeedsLogin),
            // Never sendable: a host with no adapter, queued by an older client.
            Err(e) => {
                let line = format!("{}: {e}; not kept", write.in_full());
                drop_refused(&team.paths(), sending, line, &mut out);
                continue;
            }
        };
        match sent {
            Ok(()) => {
                sending.remove();
                out.sent += 1;
            }
            Err(e) if for_good(&e) => {
                drop_refused(&team.paths(), sending, refused_line(&write, &e), &mut out);
            }
            Err(_) => out.left += 1,
        }
    }
    out
}

/// A refused write leaves the outbox once it is written down; one that cannot be stays, and the
/// next sync asks again.
fn drop_refused(paths: &TeamPaths, sending: Sending, line: String, out: &mut Waiting) {
    match keep_refused(paths, &sending.file, &line) {
        true => {
            sending.remove();
            out.refused.push(line);
        }
        false => out.left += 1,
    }
}

fn engine_file(paths: &TeamPaths) -> PathBuf {
    paths.dir.join("engine.json")
}

/// What the engine keeps of the team on this machine; empty when there is none.
fn read_local(paths: &TeamPaths) -> Local {
    std::fs::read(engine_file(paths))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// One change of `engine.json`, read again and written under its lock: an engine that wrote the
/// copy it read at its start erased what another had saved since (T102-001). Its own lock, not
/// the clone's, which a sync holds while it waits for the network. `Err`: the line to show.
fn change_local<R>(paths: &TeamPaths, f: impl FnOnce(&mut Local) -> R) -> Result<R, String> {
    let path = engine_file(paths);
    let write = || -> std::io::Result<R> {
        let mut local = match std::fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_default(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Local::default(),
            // Not an empty state: writing it would forget what this person distrusts.
            Err(e) => return Err(e),
        };
        let r = f(&mut local);
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&local).unwrap_or_default())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
        }
        std::fs::rename(&tmp, &path)?;
        Ok(r)
    };
    (crate::staging::locked(&path, write).and_then(|r| r)).map_err(|e| {
        tracing::warn!(error = %e, "team: engine.json not written");
        format!("not saved on this machine ({e}); try again")
    })
}

/// The reply's words for a chat published before.
pub const REPLACES: &str = "; it replaces the record this chat had";

/// `packet`, the work record of `session`, was published, by the engine or by `hae team publish`:
/// it no longer waits (T102-001), and the chat's end lists it again only with other work
/// (T106-001). `true` when it replaces a record published before.
pub fn published(paths: &TeamPaths, session: &str, packet: &Packet) -> bool {
    let now = Published {
        id: packet.id.clone(),
        work: hae_team::packet::work(packet),
        at: now_secs(),
    };
    change_local(paths, |l| {
        l.pending.retain(|p| p.session != session);
        l.published.insert(session.to_owned(), now).is_some()
    })
    .unwrap_or(false)
}

/// The writes the forge refused for good that the person has not heard of yet, told now
/// (T106-002): once, by whichever process says them.
pub fn tell_refused(paths: &TeamPaths) -> Vec<String> {
    if untold(paths).is_empty() {
        return Vec::new();
    }
    let tell = |l: &mut Local| {
        let news = (l.refused.iter_mut()).filter(|r| !r.told);
        news.map(|r| {
            r.told = true;
            r.line.clone()
        })
        .collect()
    };
    change_local(paths, tell).unwrap_or_else(|_| untold(paths))
}

/// [`tell_refused`] for a list the person only looks at: they stay news.
pub fn untold(paths: &TeamPaths) -> Vec<String> {
    let refused = read_local(paths).refused.into_iter();
    refused.filter(|r| !r.told).map(|r| r.line).collect()
}

/// Keeps `line` of the write `file` before it leaves the outbox. `false`: not kept.
fn keep_refused(paths: &TeamPaths, file: &Path, line: &str) -> bool {
    let refused = Refused {
        id: outbox_id(file),
        line: line.to_owned(),
        told: false,
    };
    change_local(paths, |l| {
        l.refused.push(refused);
        while l.refused.len() > REFUSED_KEPT
            && let Some(old) = l.refused.iter().position(|r| r.told)
        {
            l.refused.remove(old);
        }
    })
    .is_ok()
}

fn card_node(card: &str, label: &str, now: u64) -> NewNode {
    NewNode {
        key: card.to_owned(),
        kind: NodeKind::Card,
        label: label
            .chars()
            .take(hae_team::cards::CARD_TITLE_MAX)
            .collect(),
        text: String::new(),
        origin: Origin::Det,
        source: "team".into(),
        confidence: 1.0,
        evidence: Evidence::default(),
        valid_from: now,
        extra: json!({}),
        trust: Trust::Structural,
        author: None,
        packet: None,
    }
}

/// What a record is made of, read again before it is built, by the engine and by `hae team
/// publish` alike (T98-004): the branch's card (§6.1 rule 1, when the session ended before the
/// turn's proposer ran) and the commits made since the last build of the store. Nothing for a
/// repository outside the team's scope: no record is built there. Returns where the chat's work
/// ended (T109-002), for [`PacketInput::ended`]. `Err`: git was too slow to say which repository a
/// chat without one is in (T132-002). A chat whose start missed it gets it here.
pub fn before_record(
    project: &dyn Store,
    team: &dyn Store,
    paths: &TeamPaths,
    history: &hae_knowledge::ExtractConfig,
    scope: &hae_team::Scope,
    session: &str,
) -> Result<Option<hae_knowledge::extract::git::Ended>, Refusal> {
    use hae_knowledge::{NodeKind, Relation};
    let root = &history.root;
    let chat = project.node(&format!("ses:{session}")).ok().flatten();
    let linked = chat.as_ref().is_some_and(|chat| {
        let edges = project.edges_of(chat.id).unwrap_or_default();
        edges.iter().any(|e| {
            e.src == chat.id
                && e.relation == Relation::WorksOn
                && (project.node_by_id(e.dst).ok().flatten())
                    .is_some_and(|n| n.kind == NodeKind::Repository)
        })
    });
    let id = match hae_knowledge::extract::git::identity_or_slow(root) {
        Ok(Some(id)) if scope.contains(&id.repository) => id,
        Err(_) if chat.is_some() && !linked => return Err(Refusal::GitSlow),
        _ => return Ok(None),
    };
    let now = now_secs();
    if history.git && chat.is_some() && !linked {
        // Not the branch: it is the one checked out now, maybe not the chat's.
        let id = hae_knowledge::extract::git::Identity {
            branch: None,
            ..id.clone()
        };
        let batch = hae_knowledge::extract::git::identity_batch(&id, Some(session), now);
        if let Err(e) = project.apply(batch, now) {
            tracing::warn!(error = %e, "team: the record may miss its repository");
        }
    }
    recorded_branch_link(project, team, paths, session, now);
    let commits = hae_knowledge::extract::extract_history(history);
    let produced = Batch {
        derive: vec![hae_knowledge::Derive::Produced {
            session: Some(session.to_owned()),
        }],
        ..Batch::default()
    };
    if let Err(e) = (project.apply(commits, now)).and_then(|_| project.apply(produced, now)) {
        tracing::warn!(error = %e, "team: the record may miss the last commits");
    }
    // Where the chat's own work ended. Not a `probable` commit, proven in part or not: the record
    // names a partly one by its id, among its commits, and nowhere else (AR1).
    let mut commits: Vec<(u64, String)> = Vec::new();
    if let Ok(Some(chat)) = project.node(&format!("ses:{session}")) {
        for e in project.edges_of(chat.id).unwrap_or_default() {
            if e.src == chat.id
                && e.relation == Relation::Produced
                && e.trust != Trust::Proposed
                && let Ok(Some(n)) = project.node_by_id(e.dst)
                && n.kind == NodeKind::Commit
                && n.expired_at.is_none()
                && let Some(sha) = n.key.strip_prefix("commit:")
            {
                commits.push((n.valid_from, sha.to_owned()));
            }
        }
    }
    commits.sort();
    let commits: Vec<String> = commits.into_iter().map(|(_, sha)| sha).collect();
    Ok(Some(hae_knowledge::extract::git::ended_on(
        root, &id, &commits,
    )))
}

/// AR1: what the publish view says under the file when the record names commits that hold only a
/// part of the chat's work; `None` when it names none.
pub fn partly_said(project: &dyn Store, session: &str, packet: &Packet) -> Option<String> {
    let chat = project.node(&format!("ses:{session}")).ok().flatten()?;
    let ids: Vec<String> = (project.edges_of(chat.id).ok()?.into_iter())
        .filter(|e| e.src == chat.id && hae_knowledge::prov::partly(&e.extra).is_some())
        .filter_map(|e| project.node_by_id(e.dst).ok().flatten())
        .filter_map(|n| n.key.strip_prefix("commit:").map(str::to_owned))
        .filter(|sha| packet.commits.contains(sha))
        .map(|sha| sha.chars().take(7).collect())
        .collect();
    let (commits, them, only) = match ids.len() {
        0 => return None,
        1 => ("1 commit is".to_owned(), "it", "its id is"),
        n => (format!("{n} commits are"), "them", "their ids are"),
    };
    Some(format!(
        "{commits} partly this chat's ({}): your own edits are in {them}; only {only} sent",
        ids.join(", ")
    ))
}

/// The work records that wait for the person on this machine (`hae team status`).
pub fn pending(paths: &TeamPaths) -> Vec<PendingPublish> {
    read_local(paths).pending
}

/// The person answered "no card" for `session` in the engine: its record proposes none.
pub fn no_card(paths: &TeamPaths, session: &str) -> bool {
    read_local(paths).no_card.contains(session)
}

/// The card the branch checked out in `root` names.
fn branch_card(root: &Path) -> Option<String> {
    let id = hae_knowledge::extract::git::identity(root)?;
    hae_team::proposer::branch_card(&id.repository, id.branch.as_deref()?)
}

/// §6.1 rule 1: the session's branch names a card (`feat/42-…`, `issue-42`, …) of its
/// repository, so the session `links` it, structural, `by: branch`, in the project store (the
/// packet carries it; the proposer stops for the session, audit F3). No question is asked.
pub fn branch_link(project: &dyn Store, team: &dyn Store, root: &Path, session: &str, now: u64) {
    let Some(id) = hae_knowledge::extract::git::identity(root) else {
        return;
    };
    if let Some(branch) = &id.branch {
        link_branch(project, team, &id.repository, branch, session, now);
    }
}

/// [`branch_link`] for a session of another process (`hae team publish --session`): the branch
/// the session worked on, as the project store recorded it, not the one checked out now. The
/// person's "no card" and `/card unlink` hold here too.
pub fn recorded_branch_link(
    project: &dyn Store,
    team: &dyn Store,
    paths: &TeamPaths,
    session: &str,
    now: u64,
) {
    let local = read_local(paths);
    if local.no_card.contains(session) {
        return;
    }
    let Ok(Some(ses)) = project.node(&format!("ses:{session}")) else {
        return;
    };
    let on = hae_team::kanban::neighbours(project, &ses, Relation::WorksOn, true);
    for (_, n) in on.unwrap_or_default() {
        if n.kind == NodeKind::Branch
            && let Some((id, branch)) =
                (n.key.strip_prefix("branch:")).and_then(|k| k.split_once('@'))
            && !hae_team::proposer::branch_card(&format!("repo:{id}"), branch)
                .is_some_and(|card| local.unlinked.contains(&(session.to_owned(), card)))
        {
            link_branch(project, team, &format!("repo:{id}"), branch, session, now);
        }
    }
}

fn link_branch(
    project: &dyn Store,
    team: &dyn Store,
    repository: &str,
    branch: &str,
    session: &str,
    now: u64,
) {
    let Some(card) = hae_team::proposer::branch_card(repository, branch) else {
        return;
    };
    let label = team
        .node(&card)
        .ok()
        .flatten()
        .map(|n| n.label)
        .unwrap_or_else(|| card.clone());
    let mut batch = Batch::default();
    batch.nodes.push(card_node(&card, &label, now));
    batch.edges.push(NewEdge {
        src_key: format!("ses:{session}"),
        dst_key: card,
        relation: Relation::Links,
        origin: Origin::Det,
        source: "branch".into(),
        confidence: 1.0,
        evidence: Evidence {
            session: Some(session.to_owned()),
            ..Evidence::default()
        },
        valid_from: now,
        trust: Trust::Structural,
        author: None,
        packet: None,
        extra: json!({"by": "branch"}),
    });
    if let Err(e) = project.apply(batch, now) {
        tracing::warn!(error = %e, "team: the branch's card not linked");
    }
}

/// The cards `session` works on (its structural and confirmed links in the project store) as
/// links from `account` in the team store ([`hae_team::kanban::LOCAL`]); `true` when one is new.
/// The rows name the session only by the salted reference its record would carry, so forgetting
/// the chat finds them, and no session row is written: that would read as published.
fn own_work(
    project: &dyn Store,
    team: &dyn Store,
    team_hash: &str,
    account: &str,
    session: &str,
    now: u64,
) -> hae_team::Result<bool> {
    let Some(ses) = project.node(&format!("ses:{session}"))? else {
        return Ok(false);
    };
    let reference = hae_team::packet::session_ref(team_hash, session);
    let mut new = false;
    let mut batch = Batch::default();
    for (e, card) in hae_team::kanban::neighbours(project, &ses, Relation::Links, true)? {
        if card.kind != NodeKind::Card || e.trust == Trust::Proposed {
            continue;
        }
        let Some(on_board) = team.node(&card.key)?.filter(Node::live) else {
            continue;
        };
        let known = team.edges_of(on_board.id)?.iter().any(|l| {
            l.valid_to.is_none()
                && l.trust == e.trust
                && l.evidence.session.as_deref() == Some(reference.as_str())
        });
        new |= !known;
        batch.edges.push(NewEdge {
            src_key: account.to_owned(),
            dst_key: card.key,
            relation: Relation::Links,
            origin: e.origin,
            source: hae_team::kanban::LOCAL.into(),
            confidence: 1.0,
            evidence: Evidence {
                session: Some(reference.clone()),
                ..Evidence::default()
            },
            valid_from: now,
            trust: e.trust,
            author: Some(account.to_owned()),
            packet: None,
            extra: json!({"by": hae_team::kanban::LOCAL}),
        });
    }
    if batch.edges.is_empty() {
        return Ok(false);
    }
    let applied = team.apply(batch, now)?;
    Ok(new && applied.rejected_items == 0)
}

/// The proposer's output as `proposed` `links` edges of the session in the project store (with
/// `extra.reasons`, `score`, `share`; source `proposer`); the cards are mirrored there so the
/// edges have both ends. A confirmed or structural edge is never lowered (§3.4).
fn write_proposals(
    project: &dyn Store,
    team: &dyn Store,
    session: &str,
    proposals: &[hae_team::proposer::Proposal],
    now: u64,
) {
    let mut batch = Batch::default();
    for p in proposals {
        let label = team
            .node(&p.card)
            .ok()
            .flatten()
            .map(|n| n.label)
            .unwrap_or_else(|| p.card.clone());
        batch.nodes.push(card_node(&p.card, &label, now));
        batch.edges.push(NewEdge {
            src_key: format!("ses:{session}"),
            dst_key: p.card.clone(),
            relation: Relation::Links,
            origin: Origin::Det,
            source: "proposer".into(),
            confidence: p.share,
            evidence: Evidence {
                session: Some(session.to_owned()),
                ..Evidence::default()
            },
            valid_from: now,
            trust: Trust::Proposed,
            author: None,
            packet: None,
            extra: json!({"by": "proposer", "reasons": p.reasons, "score": p.score, "share": p.share}),
        });
    }
    if let Err(e) = project.apply(batch, now) {
        tracing::warn!(error = %e, "team: proposals not stored");
    }
}

/// The retention pass (§5.5, audit F12): `File` and `Symbol` rows and `touches` edges that came
/// from packets older than `detail_days` expire (`valid_to`; the clone can rebuild them).
/// `Person works_on Repository` keeps the counts (the builder's).
fn retention(store: &dyn Store, detail_days: u32, now: u64) {
    if detail_days == 0 {
        return;
    }
    let horizon = now.saturating_sub(u64::from(detail_days) * 86_400);
    let Ok(sessions) = hae_team::kanban::nodes_of(store, &[NodeKind::Session]) else {
        return;
    };
    let mut expire = BTreeSet::new();
    for s in sessions
        .iter()
        .filter(|s| s.packet.is_some() && s.valid_from < horizon)
    {
        let Ok(touched) = hae_team::kanban::neighbours(store, s, Relation::Touches, true) else {
            continue;
        };
        for (_, n) in touched {
            if matches!(n.kind, NodeKind::File | NodeKind::Symbol) && n.packet.is_some() {
                // still touched by a session inside the window: kept
                let recent = hae_team::kanban::neighbours(store, &n, Relation::Touches, false)
                    .unwrap_or_default()
                    .iter()
                    .any(|(_, s)| s.valid_from >= horizon);
                if !recent {
                    expire.insert(n.key.clone());
                }
            }
        }
    }
    if expire.is_empty() {
        return;
    }
    let batch = Batch {
        expire: expire.into_iter().collect(),
        ..Batch::default()
    };
    if let Err(e) = store.apply(batch, now) {
        tracing::warn!(error = %e, "team: retention pass failed");
    }
}

/// The forced ask before a write into `<data_dir>/team/` (`keys::TEAM_FILE`, T15): the clone,
/// the team store and the publishing key are Haecceity's own.
pub(crate) fn write_ask(dir: &Path, named: Vec<String>) -> PermissionAsk {
    PermissionAsk {
        permission: keys::TEAM_FILE.to_owned(),
        patterns: named,
        always: Vec::new(),
        metadata: json!({
            "kind": "team",
            "dir": dir.display().to_string(),
            "message": "this writes Haecceity's team folder directly (the team repository's clone, \
                        the team store, the publishing key): what is there is published to your \
                        team or signs as you; Haecceity updates it itself",
        }),
    }
}

/// `true` when `name` (an `open`/`recent`/`more` name) is the team store's first (audit F10);
/// [`to_team`] also looks at which store has it.
pub fn routes_to_team(name: &str) -> bool {
    TEAM_PREFIXES.iter().any(|p| name.starts_with(p))
}

/// The `knowledge` tool when a team store is open (§8.3 step 4, audit F10): registered with the
/// team store even when the project has no map; `open`, `recent` and `more` of a key with a team
/// prefix, `find` with `scope: "team"` and a `path` between two team keys go to the team store,
/// everything else to the project's core. Its definition is the project tool's plus `scope`
/// (`project`, `all`, `team`), so a session without a team keeps its pinned request.
pub struct TeamKnowledgeTool {
    pub kc: Option<Arc<crate::knowledge::KnowledgeCore>>,
    pub team: Arc<crate::team_read::TeamRead>,
    /// `knowledge.hint`: the R2 line of an empty answer.
    pub hint: bool,
}

/// `query` is the team store's (audit F10): `find` with `scope: "team"`, and a key (a path: both
/// its keys) only the team store has. The prefix decides where both stores or neither have it.
/// T97-001: by the prefix alone, a published session, its branch, files, symbols and decisions
/// were asked of the project's store and never found.
pub fn to_team(query: &Query, team: &dyn Store, project: Option<&dyn Store>) -> bool {
    let names: Vec<&str> = match query {
        Query::Find { scope, .. } => return *scope == Scope::Team,
        Query::Open { name, .. }
        | Query::Recent { name, .. }
        | Query::More { name, .. }
        | Query::Made { name, .. } => vec![name],
        Query::Path { from, to } => vec![from, to],
    };
    let has = |store: &dyn Store| {
        let live = |key: &&str| (store.node(key).ok().flatten()).is_some_and(|n| n.live());
        names.iter().all(live)
    };
    match (has(team), project.is_some_and(has)) {
        (true, false) => true,
        (false, true) => false,
        _ => names.iter().all(|n| routes_to_team(n)),
    }
}

/// `query` answered by the team store (a `find` asks it as its own project).
pub fn team_answer(team: &dyn Store, query: &Query) -> Result<Answer, String> {
    let q = match query {
        Query::Find {
            text, kinds, limit, ..
        } => Query::Find {
            text: text.clone(),
            kinds: kinds.clone(),
            limit: *limit,
            scope: Scope::Project,
        },
        q => q.clone(),
    };
    team.answer(&q, &Default::default())
        .map_err(|e| e.to_string())
}

/// A team-store answer for a model. The same S2 as the block's fields (T48-008): a stored text
/// cannot close a frame.
pub fn framed(answer: &Answer, max_chars: usize) -> String {
    let text = hae_knowledge::query::for_model(answer, max_chars);
    format!("{TEAM_FRAME}\n{}", hae_web::injection::escape(&text))
}

impl TeamKnowledgeTool {
    pub fn answer(&self, query: &Query) -> Result<crate::team_read::Read, String> {
        let project = self.kc.as_ref().map(|kc| &**kc.store());
        self.team.answer(query, project, false, &|q| match &self.kc {
            Some(kc) => kc.own(q),
            None => Err("this project has no knowledge map; only the keys of the team store (directive:, concept:, card:, person:, repo:, team:, and what was published: ses:s:, file:, sym:, decision:), a card as owner/name#4 and find with scope \"team\" are answered".into()),
        })
    }
}

impl Tool for TeamKnowledgeTool {
    fn name(&self) -> &str {
        crate::knowledge::NAME
    }

    fn definition(&self) -> ToolDefinition {
        let languages = self.kc.as_ref().map(|kc| kc.config().languages.as_slice());
        crate::knowledge::definition(languages, true)
    }

    fn execute(
        &self,
        args: Value,
        ctx: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let query: Query = serde_json::from_value(args.clone())
                .map_err(|e| ToolError::InvalidArguments(format!("knowledge: {e}")))?;
            if let Some(refused) = crate::knowledge::tool_refuses(&query) {
                return Err(refused);
            }
            ctx.permissions
                .ask(crate::knowledge::tool_ask(&query, &args))
                .await?;
            let me = TeamKnowledgeTool {
                kc: self.kc.clone(),
                team: self.team.clone(),
                hint: self.hint,
            };
            let q = query.clone();
            let read = tokio::task::spawn_blocking(move || me.answer(&q))
                .await
                .map_err(|e| ToolError::Failed(e.to_string()))?
                .map_err(ToolError::Failed)?;
            let max = self.kc.as_ref().map_or_else(
                || hae_config::KnowledgeConfig::default().tool_max_chars,
                |kc| kc.tool_max_chars(),
            );
            let mut output = read.for_model(max);
            let (mut shown, team) = (read.answer, read.from_team);
            if self.hint && crate::knowledge::is_empty_answer(&shown) {
                output.push_str(&format!("\n{}", crate::knowledge::NOTHING_ON_THE_MAP));
            }
            hae_knowledge::query::sanitize(&mut shown);
            Ok(ToolOutput {
                title: crate::knowledge::title(&query),
                output,
                metadata: json!({ "knowledge": shown, "team": team }),
            })
        })
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// T119-011: a write on another repository's item names it.
    #[test]
    fn a_write_elsewhere_names_its_repository() {
        let write = ForgeWrite {
            repo: "repo:github.com/acme/billing".into(),
            number: 18,
            kind: "comment".into(),
            text: None,
        };
        let here = Some("repo:github.com/acme/billing");
        assert_eq!(write.named(here), "comment #18");
        let shop = Some("repo:github.com/acme/shop");
        assert_eq!(write.named(shop), "comment acme/billing#18");
    }

    #[test]
    fn team_prefixes_route() {
        for k in [
            "directive:01",
            "concept:errors",
            "card:github.com/a/b#1",
            "person:x",
            "repo:x",
            "team:x",
        ] {
            assert!(routes_to_team(k), "{k}");
        }
        for k in ["file:src/a.rs", "ses:1", "pkg:core", "lib.rs"] {
            assert!(!routes_to_team(k), "{k}");
        }
    }

    /// T111-001: a write the engine let go of is sent by the next sync, also while a process it was
    /// starting still holds a copy of the lock.
    #[tokio::test]
    async fn t111_001_a_copy_of_the_lock_does_not_hold_a_kept_write_back() {
        const REPO: &str = "repo:github.com/acme/billing";
        struct Team(TeamPaths, Arc<hae_forge::test_support::ScriptedForge>);
        impl TeamStore for Team {
            fn store(&self) -> Arc<dyn Store> {
                unreachable!()
            }
            fn paths(&self) -> TeamPaths {
                self.0.clone()
            }
            fn me(&self) -> Option<Me> {
                None
            }
            fn roster(&self) -> Option<Roster> {
                None
            }
            fn vocabulary(&self) -> Option<Vocabulary> {
                None
            }
            fn published(&self) -> u64 {
                0
            }
            fn sync(&self, _: u64) -> hae_team::Result<SyncReport> {
                unreachable!()
            }
            fn publish(&self, _: &Packet, _: u64) -> hae_team::Result<VerbOutcome> {
                unreachable!()
            }
            fn run_verb(&self, _: &Verb, _: u64) -> hae_team::Result<VerbOutcome> {
                unreachable!()
            }
            fn forge(&self) -> Option<Arc<dyn hae_forge::Forge>> {
                Some(self.1.clone())
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let forge = hae_forge::test_support::ScriptedForge::new("github.com", "alice");
        forge.item(REPO, hae_forge::test_support::issue(42, "Export", 1));
        let team = Team(
            TeamPaths::new(dir.path(), "file:///team.git"),
            Arc::new(forge),
        );
        std::fs::create_dir_all(team.0.outbox()).unwrap();
        for (name, kind) in [
            ("forge-1-42-a.json", "comment"),
            ("forge-2-42-b.json", "close"),
        ] {
            let file = team.0.outbox().join(name);
            let write = json!({"repo": REPO, "number": 42, "kind": kind, "text": "later"});
            std::fs::write(&file, write.to_string()).unwrap();
            let sending = Sending::of(&file).unwrap();
            // What a child has between its fork and its program: the same open file.
            let _copy = sending.lock.try_clone().unwrap();
            // Still the engine's: a sync beside it does not send it too.
            assert_eq!(send_waiting(&team).await.left, 1, "{kind}");
            drop(sending);
            let sent = send_waiting(&team).await;
            assert_eq!((sent.sent, sent.left), (1, 0), "{kind}");
        }
        assert_eq!(team.1.writes().len(), 2);
    }

    /// A team that builds the same record of any chat and counts what leaves.
    struct Counted {
        paths: TeamPaths,
        published: AtomicUsize,
        verbs: AtomicUsize,
        /// Runs once inside the next `build`.
        during: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    }

    impl TeamStore for Counted {
        fn store(&self) -> Arc<dyn Store> {
            Arc::new(hae_knowledge::MemStore::new())
        }
        fn paths(&self) -> TeamPaths {
            self.paths.clone()
        }
        fn me(&self) -> Option<Me> {
            Some(Me {
                account: "acct:github.com/alice".into(),
                key_fingerprint: "SHA256:alice".into(),
            })
        }
        fn roster(&self) -> Option<Roster> {
            serde_json::from_value(json!({
                "v": 1, "version": 3, "name": "acme",
                "scope": {"organizations": ["github.com/acme"]},
                "leads": [], "members": [{"account": "acct:github.com/alice", "since": 1}],
            }))
            .ok()
        }
        fn vocabulary(&self) -> Option<Vocabulary> {
            None
        }
        fn published(&self) -> u64 {
            0
        }
        fn build(&self, _: &dyn Store, _: &PacketInput<'_>) -> Result<Packet, Refusal> {
            if let Some(f) = crate::run::lock(&self.during).take() {
                f();
            }
            Ok(serde_json::from_value(json!({
                "v": 1, "id": "019b0000-0000-7000-8000-000000000001",
                "author": "acct:github.com/alice", "key": "SHA256:alice",
                "level": "work", "built_at": 1700049600,
                "session": {"ref": "s:9f2a000000000000", "title": "Fix", "day": "2026-12-18", "verdict": null},
                "repository": {"key": "repo:github.com/acme/billing", "branch": "x", "base": "main", "head": "3f9c"},
                "touched": [{"path": "src/a.rs", "change": "edited", "symbols": []}],
                "commits": [], "cards": [], "concepts": [], "notes": []
            }))
            .unwrap())
        }
        fn sync(&self, _: u64) -> hae_team::Result<SyncReport> {
            unreachable!()
        }
        fn publish(&self, _: &Packet, _: u64) -> hae_team::Result<VerbOutcome> {
            self.published.fetch_add(1, Ordering::SeqCst);
            Ok(VerbOutcome::Pushed {
                commit: "0123456789abcdef".into(),
            })
        }
        fn run_verb(&self, _: &Verb, _: u64) -> hae_team::Result<VerbOutcome> {
            self.verbs.fetch_add(1, Ordering::SeqCst);
            Ok(VerbOutcome::Pushed {
                commit: "0123456789abcdef".into(),
            })
        }
    }

    fn counted(dir: &Path, publish: &str) -> (Arc<Counted>, Arc<TeamCore>) {
        let team = Arc::new(Counted {
            paths: TeamPaths::new(dir, "https://github.com/acme/team-knowledge"),
            published: AtomicUsize::new(0),
            verbs: AtomicUsize::new(0),
            during: Mutex::default(),
        });
        std::fs::create_dir_all(engine_file(&team.paths).parent().unwrap()).unwrap();
        let options = TeamOptions {
            config: TeamConfig {
                publish: publish.into(),
                ..TeamConfig::default()
            },
            project: Some(Arc::new(hae_knowledge::MemStore::new())),
            project_root: dir.to_path_buf(),
            history: crate::knowledge::extract_config(
                &hae_config::KnowledgeConfig::default(),
                dir,
                Vec::new(),
            ),
            person: true,
            secrets: Vec::new(),
            trust: None,
        };
        let core = TeamCore::new(team.clone(), options, mpsc::channel(64).0);
        (team, core)
    }

    #[test]
    fn going_back_publishes_and_withdraws_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (team, core) = counted(dir.path(), "ask");
        core.build_ended("waits");
        core.publish_now("left", None).unwrap();
        let before = core.local();
        for chat in ["waits", "left", "neither"] {
            drop(core.going_back(chat));
        }
        assert_eq!(core.local(), before);
        assert_eq!(team.published.load(Ordering::SeqCst), 1, "the person's own");
        assert_eq!(team.verbs.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn the_plan_says_whether_the_record_is_waiting_or_published() {
        use hae_protocol::RecordState::{Published, Waiting};
        let dir = tempfile::tempdir().unwrap();
        let (_, core) = counted(dir.path(), "ask");
        assert_eq!(core.record_state("a"), None);
        core.build_ended("a");
        assert_eq!(core.record_state("a"), Some(Waiting));
        // T133-004: a hash that is not the record's now publishes nothing.
        let changed = hae_protocol::text::RECORD_CHANGED;
        assert_eq!(core.publish_now("a", Some("-")).unwrap_err(), changed);
        assert_eq!(core.record_state("a"), Some(Waiting));
        let hash = core.build("a").unwrap().view_hash();
        core.publish_now("a", Some(&hash)).unwrap();
        assert_eq!(core.record_state("a"), Some(Published));
        // It waits again with other work: what teammates read is still the published one.
        let again = PendingPublish {
            session: "a".into(),
            title: String::new(),
            files: 1,
            commits: 0,
            card: None,
            proposed: false,
            folder: None,
        };
        core.change(|l| l.pending.push(again)).unwrap();
        assert_eq!(core.record_state("a"), Some(Published));
        assert_eq!(core.record_state("b"), None);
    }

    /// PG3: what waits for the person's Publish is told apart from what the next sync sends.
    #[test]
    fn a_waiting_record_says_whether_it_waits_for_the_person() {
        let dir = tempfile::tempdir().unwrap();
        let (_, core) = counted(dir.path(), "ask");
        let said = |id| {
            let r = core.record_of(id).unwrap();
            (r.state, r.publish)
        };
        core.build_ended("a");
        assert_eq!(said("a"), ("waiting", true));
        core.publish_now("a", None).unwrap();
        assert_eq!(said("a"), ("published", false));
        let kept = core
            .paths()
            .outbox()
            .join("019b0000-0000-7000-8000-000000000001.json");
        std::fs::create_dir_all(kept.parent().unwrap()).unwrap();
        std::fs::write(&kept, "{}").unwrap();
        assert_eq!(said("a"), ("waiting", false));
        std::fs::remove_file(&kept).unwrap();
        // A row written before 0.3.2 has no time, so no day is said.
        core.change(|l| l.published.get_mut("a").unwrap().at = 0)
            .unwrap();
        assert_eq!(core.record_of("a").unwrap().day, None);
        // New work beside a published one waits for the person again.
        let row = core.pending_row("a", &core.build("a").unwrap());
        core.change(|l| l.pending.push(row)).unwrap();
        assert_eq!(said("a"), ("waiting", true));
        assert_eq!(said("b"), ("none", true));
    }

    #[test]
    fn publishing_this_chat_is_refused_while_going_back_runs() {
        let dir = tempfile::tempdir().unwrap();
        let (team, core) = counted(dir.path(), "auto");
        let sent = || team.published.load(Ordering::SeqCst);
        let back = core.going_back("a");
        assert_eq!(core.publish_now("a", None).unwrap_err(), GOING_BACK);
        core.build_ended("a");
        assert_eq!((sent(), core.record_state("a")), (0, None));
        core.publish_now("b", None).unwrap();
        drop(back);
        core.publish_now("a", None).unwrap();
        assert_eq!(sent(), 2);
        // Built before the going-back and sent after it: it would still tell of what left.
        let late = core.clone();
        *crate::run::lock(&team.during) = Some(Box::new(move || drop(late.going_back("a"))));
        assert_eq!(core.publish_now("a", None).unwrap_err(), GOING_BACK);
        assert_eq!(sent(), 2);
        core.publish_now("a", None).unwrap();
    }
}
