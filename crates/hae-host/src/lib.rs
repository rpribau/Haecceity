//! The host library (UI1b, `docs/design/UI.md` §2.1): everything between the parsed command line
//! and a running engine, shared by every front end. `hae` (TUI and headless `run`) uses it
//! today; `hae serve` (UI4b), its slots (UI3) and the ACP adapter start engines through the
//! same [`Host`]. The order of the checks is the order `main.rs` had, so every stderr line and
//! exit code stays the same.

pub mod attach;
pub mod auto_respond;
pub mod catalog;
pub mod doctor;
pub mod folders;
pub mod places;
pub mod settings;
pub mod setup;
pub mod start_notice;
pub mod update;

pub use hae_core::home_warning;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result};
use hae_config::AgentMode;
use hae_config::{LoadOptions, LoadedConfig};
use hae_core::{EngineDeps, EngineHandle, SessionStore};
use hae_protocol::commands::{self as cmd, Busy, CommandDef, Group, Run};
use hae_protocol::{Message, PermissionMode};
use hae_provider::{Provider, ProviderSet};
use hae_tools::ToolRegistry;

pub use hae_protocol::catalog::{CommandInfo, CommandSource, ModelChoice};

pub mod gate;
mod ring;
pub mod slots;
mod snapshot;

pub use gate::ConnectionInfo;
pub use ring::{RING_BYTES, RING_EVENTS};
pub use slots::{Control, Notice, Slots, SlotsConfig, TrustLogEntry};

/// The snapshot after each of `notices`, computed by the code a slot runs, with `file(seq)`
/// standing in for the session file read at the idle point `seq`. For conformance tests.
#[doc(hidden)]
pub fn snapshots_after_each(
    slot: &str,
    mode: PermissionMode,
    history: Vec<Message>,
    notices: &[Notice],
    file: &dyn Fn(u64) -> Option<Vec<Message>>,
) -> Vec<hae_protocol::wire::Snapshot> {
    let mut state = snapshot::State::new(String::new(), mode, history);
    notices
        .iter()
        .map(|notice| {
            let seq = notice.seq();
            let reload = |_: &str| {
                file(seq).map(|messages| hae_core::Session {
                    messages,
                    ..Default::default()
                })
            };
            state.apply(notice, &reload);
            state.snapshot(slot, false)
        })
        .collect()
}

/// The config of `cwd` with the command line's overrides: `--model`, `--agent` and
/// `hae run --check` (an explicit check always runs and counts: exit 4 is read from the
/// verdict, T38-003). The options are returned too: their `env` feeds [`providers`].
pub fn load_config(
    cwd: PathBuf,
    model: Option<&str>,
    agent: Option<&str>,
    check: Option<&str>,
) -> Result<(LoadOptions, LoadedConfig)> {
    let mut options = LoadOptions::from_process(cwd);
    let mut overrides = serde_json::Map::new();
    if let Some(model) = model {
        overrides.insert("model".into(), model.into());
    }
    if let Some(agent) = agent {
        overrides.insert("default_agent".into(), agent.into());
    }
    if let Some(check) = check {
        overrides.insert(
            "verify".into(),
            serde_json::json!({ "command": check, "report": true }),
        );
    }
    if !overrides.is_empty() {
        options.cli_overrides = Some(overrides.into());
    }
    let loaded = hae_config::load(&options)?;
    Ok((options, loaded))
}

/// Every configured provider; none is contacted and no key is checked yet. A provider's key
/// comes from its config, the environment, `env_file`, then (FR5) the key file of the data folder
/// of `options.env`.
pub fn providers(loaded: &LoadedConfig, options: &LoadOptions) -> ProviderSet {
    ProviderSet::new(&loaded.config, &options.env, loaded.project_root.clone())
        .with_keys(hae_config::keys::dir_in(&options.env))
}

/// `<state_dir>/learn/ledger.jsonl`, the failure ledger `hae learn` reads.
pub fn ledger_path() -> Option<PathBuf> {
    hae_config::state_dir().map(|d| d.join("learn").join("ledger.jsonl"))
}

/// What a front end lists: the model picker, the slash commands that are not built-ins of the
/// front end, core's built-ins, the primary agents and the models agents pin.
#[derive(Debug, Clone)]
pub struct Catalogs {
    pub models: Vec<ModelChoice>,
    /// Custom commands, ready skills and core's `learn` (built-ins come from their defs).
    pub commands: Vec<CommandInfo>,
    /// Core's built-ins (`learn` only while its agent exists).
    pub core_builtins: Vec<CommandDef>,
    pub agents: Vec<String>,
    /// SA7c: the subagents the person can name (`/task @name`, `@name`), for the page's `@` list.
    pub subagents: Vec<hae_protocol::SubagentInfo>,
    /// agent → model, for every agent that pins one.
    pub pinned: BTreeMap<String, String>,
}

/// One loaded config, its providers, catalogs and session store; engines are started from it.
pub struct Host {
    loaded: LoadedConfig,
    providers: Arc<dyn Provider>,
    /// FR2: the same providers, typed, when the host built them from the config ([`Host::new`],
    /// [`Host::setup`]): the set-up reads their environment and key folder and calls `forget`.
    set: Option<Arc<ProviderSet>>,
    /// FR2: the set-up's standalone knowledge build was started (once per host).
    reading: std::sync::Once,
    catalogs: Catalogs,
    /// T73: the account's live Claude picker, when Claude Code is installed ([`Host::models`]).
    claude: Option<Arc<ClaudePicker>>,
    store: SessionStore,
    data: PathBuf,
    /// `<state_dir>`: the trust store and the ledger.
    state: Option<PathBuf>,
    cwd: PathBuf,
    /// The front end's own built-ins (`/help` lists them, files cannot take their names).
    front_end: Vec<CommandDef>,
    /// S2: how to load the config again for each new engine (`hae serve`), so a change
    /// `/config set` saved applies to new chats; `None` keeps the config loaded at start.
    reload: Option<LoadOptions>,
    /// WE9: the process's web engine, built on first use from the start's config (one `Net`, so one
    /// per-host bucket for every chat; a `web` change applies at the next start). `None` inside when
    /// it could not be built.
    web: std::sync::OnceLock<Option<Arc<hae_core::web::WebStack>>>,
    /// ST0 (`[A7]`): what `settings/get` served each connection (ST2 fills it).
    settings: settings::Memory,
    /// SIDEBAR.md §5.2: what the last `places/list` read of each chat file.
    chats: hae_core::ChatHeads,
    /// SIDEBAR.md §5.4 ([`Host::with_gone`]).
    gone: bool,
    /// ST3a (§7.4): why the last reload failed, in fixed words; `None` once it loads again.
    problem: std::sync::Mutex<Option<String>>,
}

/// How [`Host::spawn`] starts an engine.
#[derive(Debug, Clone)]
pub struct SpawnOptions {
    /// A session id to continue (see [`Host::resolve_resume`]).
    pub resume: Option<String>,
    pub mode: PermissionMode,
    /// `--yolo` was given: yolo is reachable.
    pub yolo: bool,
    /// A run without a person at a screen (`hae run`): ledger mode `run`, no trust screen.
    pub headless: bool,
    /// The person gate (T54B) passed: this engine's commands may write for a person and read a
    /// past chat in its long form (`CommandCtx::config_write`). A TUI is one; a stdio or ACP
    /// client never is, whatever it declared.
    pub person: bool,
    /// `ask_user` is offered in every mode (`EngineDeps::questions`).
    pub questions: bool,
    /// The front end draws the `snippet` tool's ask whole (`EngineDeps::snippet_ask`).
    pub snippet_ask: bool,
    /// What the person uploaded to this chat and has not sent (`EngineDeps::uploads`).
    pub uploads: hae_core::attach::Uploads,
}

impl Host {
    /// Checks what the engine would otherwise only report as an event, so the error reaches
    /// stderr first: the main model's provider (a missing key or `base_url`; other providers on
    /// first use), the agents, the data directory.
    pub fn new(
        loaded: LoadedConfig,
        providers: ProviderSet,
        cwd: PathBuf,
        front_end: Vec<CommandDef>,
    ) -> Result<Self> {
        let model = loaded
            .config
            .model
            .as_deref()
            .unwrap_or(hae_config::DEFAULT_MODEL);
        providers.get(&loaded.config.parse_model_ref(model).0)?;
        Self::setup(loaded, providers, cwd, front_end)
    }

    /// FR2 (`docs/design/V0.3.1.md` §5.4): [`Host::new`] without the main provider's check, for
    /// the set-up: an engine spawned from it reports a missing key as an event on its first turn.
    pub fn setup(
        loaded: LoadedConfig,
        providers: ProviderSet,
        cwd: PathBuf,
        front_end: Vec<CommandDef>,
    ) -> Result<Self> {
        let data = hae_config::data_dir().context("cannot determine the data directory")?;
        let host = Self::setup_in(
            loaded,
            providers,
            cwd,
            front_end,
            data,
            hae_config::state_dir(),
        )?;
        let env = hae_config::legacy::process_env();
        Ok(host.with_claude(&env))
    }

    /// [`Host::setup`] on given folders (tests and embedders), keeping the typed provider set.
    pub fn setup_in(
        loaded: LoadedConfig,
        providers: ProviderSet,
        cwd: PathBuf,
        front_end: Vec<CommandDef>,
        data: PathBuf,
        state: Option<PathBuf>,
    ) -> Result<Self> {
        let set = Arc::new(providers);
        let mut host = Self::from_parts(loaded, set.clone(), cwd, front_end, data, state)?;
        host.set = Some(set);
        Ok(host)
    }

    /// The typed provider set ([`Host::setup_in`]); `None` for a host built from given parts.
    pub fn provider_set(&self) -> Option<&Arc<ProviderSet>> {
        self.set.as_ref()
    }

    /// The data folder (sessions, tool output, the knowledge store).
    pub fn data_dir(&self) -> &std::path::Path {
        &self.data
    }

    /// The state folder (the trust store, the ledger).
    pub fn state_dir(&self) -> Option<&std::path::Path> {
        self.state.as_deref()
    }

    /// The working directory engines start in.
    pub fn cwd(&self) -> &std::path::Path {
        &self.cwd
    }

    /// Runs `start` the first time it is called on this host (FR2: the reading build).
    pub(crate) fn once_reading(&self, start: impl FnOnce()) {
        self.reading.call_once(start);
    }

    /// [`Host::new`] without the provider check, on given folders: an embedder's or a test's
    /// provider, `data` for sessions and tool output, `state` for the trust store and ledger.
    pub fn from_parts(
        loaded: LoadedConfig,
        providers: Arc<dyn Provider>,
        cwd: PathBuf,
        front_end: Vec<CommandDef>,
        data: PathBuf,
        state: Option<PathBuf>,
    ) -> Result<Self> {
        let catalogs = catalogs_of(&loaded, &front_end)?;
        let store = SessionStore {
            dir: data.join("sessions"),
        };
        Ok(Self {
            loaded,
            providers,
            set: None,
            reading: std::sync::Once::new(),
            catalogs,
            claude: None,
            store,
            data,
            state,
            cwd,
            front_end,
            reload: None,
            web: std::sync::OnceLock::new(),
            settings: settings::Memory::default(),
            chats: hae_core::ChatHeads::default(),
            gone: false,
            problem: std::sync::Mutex::new(None),
        })
    }

    /// [`Catalogs::commands`] with the prompt snippets as their files are now: one saved or deleted
    /// in a chat shows in the next list.
    pub fn commands(&self) -> Vec<CommandInfo> {
        let mut commands = self.catalogs.commands.clone();
        commands.retain(|c| !c.snippet);
        let now = slash_commands(&self.current(), &self.front_end, false);
        for c in now.into_iter().filter(|c| c.snippet) {
            if !commands.iter().any(|known| known.name == c.name) {
                commands.push(c);
            }
        }
        commands
    }

    /// What `settings/get` served each connection (`[A7]`).
    pub fn settings(&self) -> &settings::Memory {
        &self.settings
    }

    /// Use `web` as the process's web engine (tests: one over the fixture web) instead of building it.
    pub fn with_web(self, web: Arc<hae_core::web::WebStack>) -> Self {
        let _ = self.web.set(Some(web));
        self
    }

    /// The process's web engine (`hae_core::web::build` on first use).
    pub fn web(&self) -> Option<Arc<hae_core::web::WebStack>> {
        self.web
            .get_or_init(|| {
                let config_dir = hae_config::config_dir();
                hae_core::web::build(
                    &self.loaded,
                    &self.data,
                    self.state.as_deref(),
                    config_dir.as_deref(),
                )
                .map_err(|e| tracing::warn!(error = %e, "web engine not started"))
                .ok()
                .map(Arc::new)
            })
            .clone()
    }

    /// Load the config again with `options` for every new engine ([`Host::current`]).
    pub fn with_reload(mut self, options: LoadOptions) -> Self {
        self.reload = Some(options);
        self
    }

    /// 0.3.2 ST2: the options [`Host::current`] loads with; the settings verbs load an edit with
    /// them before writing it. `None`: this host never reads its config again.
    pub fn reload_options(&self) -> Option<&LoadOptions> {
        self.reload.as_ref()
    }

    /// The config a new engine starts with: loaded again when [`Host::with_reload`] was given,
    /// else the start's. ST3a: a load that fails now keeps the config of the start, is kept for
    /// [`Host::config_problem`], and is said in the new chat's start warnings (no longer silent).
    pub fn current(&self) -> LoadedConfig {
        let result = self.reload.as_ref().map(hae_config::load);
        let problem = result
            .as_ref()
            .and_then(|r| r.as_ref().err())
            .map(start_notice::problem);
        *self.problem.lock().unwrap_or_else(|e| e.into_inner()) = problem.clone();
        match result {
            Some(Ok(mut loaded)) => {
                if self.gone {
                    loaded.project_root.clone_from(&self.loaded.project_root);
                }
                loaded
            }
            Some(Err(_)) => {
                // T81-010: the loader's own words can quote a value.
                tracing::warn!(
                    error = problem,
                    "config reload failed; new chats keep the config of the start"
                );
                let mut loaded = self.loaded.clone();
                if let Some(problem) = problem {
                    loaded
                        .warnings
                        .insert(0, start_notice::reload_warning(&problem));
                }
                loaded
            }
            None => self.loaded.clone(),
        }
    }

    /// ST3a: why the settings did not load at the last [`Host::current`], in fixed words (a path,
    /// a line, a reason; never a value). `None`: it loaded, or the host does not reload.
    pub fn config_problem(&self) -> Option<String> {
        self.problem
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// SIDEBAR.md §5.4, R17: the engine of a project whose folder is not there. The config was loaded
    /// in Haecceity's own empty folder; the chats are those of `folder`, to be read and no more.
    pub fn with_gone(mut self, folder: PathBuf) -> Self {
        self.loaded.project_root = folder;
        self.gone = true;
        self
    }

    pub fn is_gone(&self) -> bool {
        self.gone
    }

    /// The home engine (SIDEBAR.md D3): its chats have no folder, and it alone answers `places/*`.
    pub fn is_home(&self) -> bool {
        self.loaded.no_project && !self.gone
    }

    pub fn loaded(&self) -> &LoadedConfig {
        &self.loaded
    }

    pub fn catalogs(&self) -> &Catalogs {
        &self.catalogs
    }

    /// [`Host::catalogs`] and the config, as the files are now: an agent or a command saved in
    /// Settings is listed at once (a new chat runs it). Agents that do not resolve keep the
    /// start's lists.
    pub fn catalogs_now(&self) -> (LoadedConfig, Catalogs) {
        let loaded = self.current();
        let catalogs =
            catalogs_of(&loaded, &self.front_end).unwrap_or_else(|_| self.catalogs.clone());
        (loaded, catalogs)
    }

    /// Offer the `claude-subscription` rows of Claude Code as found in `env` ([`Host::models`]).
    pub fn with_claude(mut self, env: &BTreeMap<String, String>) -> Self {
        self.claude = ClaudePicker::new(&self.loaded, env);
        self
    }

    /// The model picker's rows: [`model_choices`] of the config as it is now and the `claude-subscription` rows (the
    /// account's live ones once its handshake answered, else the pinned table with the reason).
    pub fn models(&self) -> Vec<ModelChoice> {
        let mut models = model_choices(&self.current().config);
        if let Some(claude) = &self.claude {
            models.extend(claude.choices());
        }
        // T99-011: a provider with no key cannot serve its models; the picker says so.
        if let Some(set) = &self.set {
            let mut no_key = std::collections::BTreeMap::new();
            for m in &mut models {
                if *no_key.entry(m.provider.clone()).or_insert_with(|| {
                    matches!(
                        set.get(&m.provider),
                        Err(hae_provider::ProviderError::MissingApiKey { .. })
                    )
                }) {
                    // First: a row that says something else too still says this (T108-007).
                    m.note = Some(match m.note.take() {
                        Some(note) => format!("no key, {note}"),
                        None => "no key".into(),
                    });
                }
            }
        }
        models
    }

    /// The `claude-subscription` routes the first-run model step offers (live, else pinned).
    pub fn claude_routes(&self) -> Vec<String> {
        let prefix = format!("{}/", hae_config::CLAUDE_SUBSCRIPTION);
        let rows = self
            .claude
            .as_ref()
            .map(|c| c.choices())
            .unwrap_or_default();
        rows.into_iter()
            .filter_map(|m| m.id.strip_prefix(&prefix).map(str::to_owned))
            .collect()
    }

    pub fn store(&self) -> &SessionStore {
        &self.store
    }

    pub fn project_root(&self) -> &std::path::Path {
        &self.loaded.project_root
    }

    /// Forget's store write, done once here before any slot hears the Forget (T44-015): every
    /// engine then drops its copy of an approval that is no longer on disk, an unattended slot's
    /// included (engines read the store once, at open).
    pub fn forget_stored(&self, kind: hae_protocol::TrustKind, id: &str) {
        // T54B: a server of the person's `mcp.json` is approved in the user store.
        let mut store = if kind == hae_protocol::TrustKind::Mcp
            && self.current().tool_mcp_servers.contains(id)
        {
            hae_core::TrustStore::user(self.state.as_deref())
        } else {
            hae_core::TrustStore::open(self.state.as_deref(), self.project_root())
        };
        if let Err(e) = store.forget(kind, id) {
            tracing::warn!(target: "hae::trust", error = %e, "forget: the trust store was not changed");
        }
    }

    /// The front end's own built-ins (the TUI's, or `hae serve`'s web commands).
    pub fn front_end(&self) -> &[CommandDef] {
        &self.front_end
    }

    /// Every built-in: core's, then the front end's.
    pub fn builtin_defs(&self) -> Vec<CommandDef> {
        let mut defs = hae_core::commands::builtin_commands();
        defs.extend(self.front_end.iter().copied());
        defs
    }

    /// `--continue` (the latest session of this project) or `--session <id>`.
    pub fn resolve_resume(&self, latest: bool, id: Option<String>) -> Result<Option<String>> {
        Ok(match (latest, id) {
            (true, _) => {
                let (found, skipped) = self.store.latest_noting(&self.loaded.project_root)?;
                for line in skipped {
                    eprintln!("hae: --continue: {line}");
                }
                Some(found.context("no session to continue")?.id)
            }
            (false, id) => id,
        })
    }

    /// The transcript of `resume`, shown before the first prompt (T29-002); empty for none. A
    /// chat written before 0.3.2 gives references to its pictures, never their bytes (AT2, the
    /// engine that opens it does the same, says what failed and saves it).
    pub fn history(&self, resume: Option<&str>) -> Result<Vec<Message>> {
        Ok(match resume {
            Some(id) => self.resumed(id)?.messages,
            None => Vec::new(),
        })
    }

    /// The saved chat `id`, with [`Host::history`]'s messages.
    pub(crate) fn resumed(&self, id: &str) -> Result<hae_core::Session> {
        let mut session = self.store.load(id)?;
        self.store.move_pictures(id, &mut session.messages);
        Ok(session)
    }

    /// Starts an engine on a clone of the loaded config, with the built-in tools, MCP started,
    /// the ledger when `learn.ledger` is on, and the front end's built-ins.
    pub fn spawn(&self, s: SpawnOptions) -> EngineHandle {
        self.spawn_with(self.loaded.clone(), s)
    }

    /// [`Host::spawn`] on `loaded` (from [`Host::current`]).
    pub fn spawn_with(&self, loaded: LoadedConfig, s: SpawnOptions) -> EngineHandle {
        let ledger = (self.state.as_ref())
            .map(|d| d.join("learn").join("ledger.jsonl"))
            .filter(|_| loaded.config.learn.ledger)
            .map(|path| hae_core::Ledger {
                path,
                mode: if s.headless { "run" } else { "tui" }.to_owned(),
            });
        hae_core::spawn_with_mode(
            EngineDeps {
                config: loaded,
                provider: self.providers.clone(),
                tools: ToolRegistry::with_builtins(),
                start_mcp: true,
                store: self.store.clone(),
                resume: s.resume,
                cwd: self.cwd.clone(),
                spill_dir: self.data.join("tool-output"),
                ledger,
                questions: s.questions,
                trust_state_dir: self.state.clone(),
                commands: self.front_end.clone(),
                trust_screen: !s.headless,
                config_write: s.person,
                snippet_ask: s.snippet_ask,
                uploads: s.uploads,
                knowledge: None,
                team: None,
                config_reload: self.reload.clone(),
                web: self.web(),
            },
            s.mode,
            s.yolo,
        )
    }
}

/// The lists a front end draws, as `loaded` has them.
fn catalogs_of(loaded: &LoadedConfig, front_end: &[CommandDef]) -> Result<Catalogs> {
    let resolved = hae_core::resolve_agents(&loaded.config)?.0;
    let learn = resolved.contains_key("learn");
    let core_builtins: Vec<CommandDef> = hae_core::commands::builtin_commands()
        .into_iter()
        .filter(|d| learn || d.name != "learn")
        .collect();
    let commands = slash_commands(loaded, front_end, learn);
    let models = model_choices(&loaded.config);
    let pinned = resolved
        .values()
        .filter_map(|a| Some((a.name.clone(), a.model.clone()?)))
        .collect();
    let agents: Vec<String> = resolved
        .values()
        .filter(|a| a.mode != AgentMode::Subagent && !a.hidden)
        .map(|a| a.name.clone())
        .collect();
    let built_in: Vec<String> = hae_core::builtin_agents()
        .into_iter()
        .map(|a| a.name)
        .collect();
    let subagents = hae_core::person_subagents(&loaded.config)
        .into_iter()
        .map(|(name, read_only)| {
            let a = resolved.get(&name);
            hae_protocol::SubagentInfo {
                built_in: built_in.contains(&name),
                description: a.and_then(|a| a.description.clone()),
                model: a.and_then(|a| a.model.clone()),
                name,
                read_only,
                file: false, // looked at when the list is asked for (`agents/list`)
            }
        })
        .collect();
    Ok(Catalogs {
        models,
        commands,
        core_builtins,
        agents,
        subagents,
        pinned,
    })
}

/// The model picker's rows: the measured profiles (the Nemotron table first), as the engine sees
/// them without `models.<id>`, but for its `images`; then configured `models` keys that look
/// like chat models.
pub fn model_choices(config: &hae_config::Config) -> Vec<ModelChoice> {
    use hae_provider::profile::{builtin_ids, resolve};
    let nvidia = hae_config::DEFAULT_PROVIDER;
    let choice = |id: &str,
                  provider: &str,
                  profile: hae_provider::ModelProfile,
                  note: Option<String>| ModelChoice {
        images: Some(profile.images),
        id: id.to_owned(),
        provider: provider.to_owned(),
        context_window: profile.context_window.unwrap_or(0),
        reasoning: profile.thinks(),
        // The picker's `low`/`medium` (PV3: also the effort kinds' words).
        verified_budgets: profile.level_budgets(),
        note,
        name: Some(short_name(id)),
        aliases: Vec::new(),
    };
    let mut models: Vec<_> = builtin_ids()
        .into_iter()
        .map(|id| {
            let mut profile = resolve(nvidia, id, None, None);
            // What the front ends warn by is what the engine will do.
            let ov = (config.models.iter())
                .find(|(key, _)| config.parse_model_ref(key) == (nvidia.to_owned(), id.to_owned()));
            if let Some(images) = ov.and_then(|(_, ov)| ov.images) {
                profile.images = images;
            }
            let note = profile.note.clone();
            choice(id, nvidia, profile, note)
        })
        .collect();
    models.extend(
        config
            .models
            .iter()
            .filter(|(id, _)| {
                hae_provider::profile::builtin(nvidia, id).is_none()
                    && hae_provider::looks_like_chat(id)
            })
            .map(|(id, ov)| {
                let (provider, model) = config.parse_model_ref(id);
                let profile = resolve(&provider, &model, None, Some(ov));
                choice(
                    id,
                    &provider,
                    profile,
                    Some("not in hae's table".to_owned()),
                )
            }),
    );
    models
}

/// A row's name: the id's last path segment (`nvidia/nemotron-3-ultra` → `nemotron-3-ultra`);
/// the provider is the group heading.
fn short_name(id: &str) -> String {
    id.rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(id)
        .to_owned()
}

/// T73: the account's live Claude picker, asked once per process in the background (the CLI's
/// handshake, never waited for); until it answers, and when it fails, the pinned table.
pub struct ClaudePicker {
    env: BTreeMap<String, String>,
    provider: hae_provider::ClaudeCodeProvider,
    started: std::sync::atomic::AtomicBool,
    answer:
        std::sync::Mutex<Option<Result<Vec<hae_provider::claude_code::setup::PickerRow>, String>>>,
}

impl ClaudePicker {
    /// `None` when Claude Code is not installed where Haecceity runs or the provider is off.
    fn new(loaded: &LoadedConfig, env: &BTreeMap<String, String>) -> Option<Arc<Self>> {
        if !hae_provider::claude_code::setup::installed(env) {
            return None;
        }
        let config = loaded
            .config
            .provider_config(hae_config::CLAUDE_SUBSCRIPTION)?;
        // The same strip list the provider set uses: no other provider's key reaches the child.
        let mut strip: Vec<String> = loaded.config.provider_key_names().into_iter().collect();
        strip.push("HAE_CONFIG_CONTENT".to_owned());
        strip.push("SENTINEL_CONFIG_CONTENT".to_owned());
        Some(Arc::new(Self {
            env: env.clone(),
            provider: hae_provider::ClaudeCodeProvider::new(&config, env, &strip),
            started: false.into(),
            answer: Default::default(),
        }))
    }

    /// The rows now; the first call starts the handshake in the background.
    fn choices(self: &Arc<Self>) -> Vec<ModelChoice> {
        if !self.started.swap(true, std::sync::atomic::Ordering::SeqCst)
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            let me = self.clone();
            runtime.spawn(async move {
                let answer = me.provider.discover_models().await;
                *me.answer.lock().unwrap_or_else(|e| e.into_inner()) = Some(answer);
            });
        }
        let answer = self
            .answer
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        claude_choices(&self.env, answer.as_ref())
    }
}

/// `hae models --provider claude-subscription`: the account's routes, and why they are the
/// built-in ones when the handshake gave none; `None` when Claude Code is not installed.
pub async fn claude_listing(
    loaded: &LoadedConfig,
    env: &BTreeMap<String, String>,
) -> Option<(Vec<String>, Option<String>)> {
    let picker = ClaudePicker::new(loaded, env)?;
    Some(match picker.provider.discover_models().await {
        Ok(rows) => (rows.into_iter().map(|r| r.id).collect(), None),
        Err(why) => (
            hae_provider::claude_code::catalog::picker_routes()
                .into_iter()
                .map(|(route, _)| route)
                .collect(),
            Some(format!("built-in list: {why}")),
        ),
    })
}

/// The Claude routes of `claude-subscription` (CS1), offered when Claude Code is installed where
/// Haecceity runs (a `PATH` and install-directory lookup; nothing is started here). `live` is the
/// account's own picker once it answered; `Err(reason)` or `None` (not asked yet) gives the
/// pinned table, the first row saying why when there is a reason. Access-gated models are never
/// listed from the table.
pub fn claude_choices(
    env: &BTreeMap<String, String>,
    live: Option<&Result<Vec<hae_provider::claude_code::setup::PickerRow>, String>>,
) -> Vec<ModelChoice> {
    use hae_provider::claude_code::{catalog, setup};
    if !setup::installed(env) {
        return Vec::new();
    }
    let provider = hae_config::CLAUDE_SUBSCRIPTION;
    let pinned = catalog::picker_routes();
    let rows: Vec<setup::PickerRow> = match live {
        Some(Ok(rows)) => rows.clone(),
        other => {
            let why = match other {
                Some(Err(reason)) => format!("built-in list: {reason}"),
                _ => String::new(),
            };
            (pinned.iter().enumerate())
                .map(|(i, (route, canonical))| setup::PickerRow {
                    id: route.clone(),
                    label: catalog::label(canonical),
                    note: if i == 0 { why.clone() } else { String::new() },
                })
                .collect()
        }
    };
    rows.into_iter()
        .map(|row| {
            let route = row.id;
            // An unpinned live row is sized and tuned by the profile rule for an unknown id.
            let profile = hae_provider::profile::resolve(provider, &route, None, None);
            let canonical = pinned.iter().find(|(r, _)| *r == route).map(|(_, c)| *c);
            ModelChoice {
                images: Some(profile.images),
                id: format!("{provider}/{route}"),
                provider: provider.to_owned(),
                context_window: profile.context_window.unwrap_or(0),
                reasoning: profile.thinks(),
                verified_budgets: profile.level_budgets(),
                note: Some(row.note).filter(|n| !n.is_empty()),
                name: Some(row.label),
                // `sonnet`, `claude-sonnet-5-5`: what a config may name for this row.
                aliases: canonical
                    .into_iter()
                    .flat_map(|canonical| {
                        (catalog::ALIASES.iter())
                            .filter(move |(_, target)| *target == canonical)
                            .map(|(alias, _)| *alias)
                            .chain([canonical])
                    })
                    .filter(|a| *a != route)
                    .map(|a| format!("{provider}/{a}"))
                    .collect(),
            }
        })
        .collect()
}

/// The slash commands that are not built-ins: custom commands, then ready skills (SK4: yours and
/// the project's, ready with the built-in tools and `user-invocable`, never under a built-in's or
/// a command's name; installed skills are left out, their approval is only known to the engine),
/// then core's `learn` while its agent exists and no `command.learn` replaces it.
pub fn slash_commands(
    loaded: &LoadedConfig,
    front_end: &[CommandDef],
    learn: bool,
) -> Vec<CommandInfo> {
    let mut builtins = hae_core::commands::builtin_commands();
    builtins.extend(front_end.iter().copied());
    let row = |name: &str, summary: String, takes_args, source, project| CommandInfo {
        name: name.to_owned(),
        aliases: Vec::new(),
        summary,
        args: String::new(),
        takes_args,
        group: Group::Extensions,
        run: Run::Turn,
        source,
        project,
        busy: Busy::Wait,
        hidden: false,
        snippet: false,
    };
    let mut commands: Vec<_> = loaded
        .config
        .command
        .iter()
        .filter(|(name, command)| !command.snippet || cmd::shadowed(&builtins, name).is_none())
        .map(|(name, command)| CommandInfo {
            snippet: command.snippet,
            ..row(
                name,
                command
                    .description
                    .clone()
                    .unwrap_or_else(|| "custom command".to_owned()),
                command.template.contains("$ARGUMENTS")
                    || (1..=9).any(|i| command.template.contains(&format!("${i}"))),
                CommandSource::Custom,
                loaded.project_commands.contains(name),
            )
        })
        .collect();
    for skill in &loaded.skills {
        if !skill.user_invocable()
            || cmd::find(&builtins, &skill.name).is_some()
            || loaded.config.command.contains_key(&skill.name)
            || hae_config::readiness(skill, hae_config::BUILTIN_TOOLS).is_err()
        {
            continue;
        }
        let hint = skill.argument_hint();
        commands.push(row(
            &skill.name,
            match hint {
                Some(hint) => format!("{hint}  {}", skill.description),
                None => skill.description.clone(),
            },
            hint.is_some(),
            CommandSource::Skill,
            skill.origin == hae_config::ConfigOrigin::Project,
        ));
    }
    if learn
        && !loaded.config.command.contains_key("learn")
        && let Some(def) = builtins.iter().find(|d| d.name == "learn")
    {
        commands.push(CommandInfo::builtin(def));
    }
    commands
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_choices_name_their_provider() {
        let mut config = hae_config::Config::default();
        config.models.insert(
            "openrouter/acme/chat-1".into(),
            serde_json::from_value(serde_json::json!({ "context_window": 1000 })).unwrap(),
        );
        let models = model_choices(&config);
        assert!(
            models
                .iter()
                .filter(|m| m.note.as_deref() != Some("not in hae's table"))
                .all(|m| m.provider == hae_config::DEFAULT_PROVIDER)
        );
        let custom = models
            .iter()
            .find(|m| m.id == "openrouter/acme/chat-1")
            .unwrap();
        assert_eq!(custom.provider, "openrouter");
        assert_eq!(custom.context_window, 1000);
    }

    /// AT9: the chip's warning and **Change model** read this field.
    #[test]
    fn a_row_says_whether_its_model_sees_pictures() {
        let mut config = hae_config::Config::default();
        let ultra = "nvidia/nemotron-3-ultra-550b-a55b";
        let vl = "nvidia/nemotron-3.5-super-vl-120b-a12b";
        let images = |config: &hae_config::Config, id: &str| {
            let rows = model_choices(config);
            rows.iter().find(|m| m.id == id).unwrap().images
        };
        assert_eq!(images(&config, ultra), Some(false));
        assert_eq!(images(&config, vl), Some(true));
        for (key, says) in [
            (ultra, true),
            (vl, false),
            ("nvidia/z-ai/glm-5.3-flash", false),
            ("ollama/qwen3-vl:8b", true),
        ] {
            let ov = serde_json::from_value(serde_json::json!({ "images": says })).unwrap();
            config.models.insert(key.into(), ov);
        }
        assert_eq!(images(&config, ultra), Some(true));
        assert_eq!(images(&config, vl), Some(false));
        assert_eq!(images(&config, "z-ai/glm-5.3-flash"), Some(false));
        assert_eq!(images(&config, "ollama/qwen3-vl:8b"), Some(true));
    }

    #[test]
    fn claude_rows_only_when_claude_code_is_installed() {
        let dir = tempfile::tempdir().unwrap();
        let env = |path: &std::path::Path| {
            std::collections::BTreeMap::from([
                ("PATH".to_owned(), path.display().to_string()),
                ("HOME".to_owned(), path.display().to_string()),
                (
                    hae_provider::claude_code::setup::OVERRIDE_ENV.to_owned(),
                    path.join("claude").display().to_string(),
                ),
            ])
        };
        let claude = dir.path().join("claude");
        hae_testkit::write_program(&claude, "#!/bin/sh\n").unwrap();
        let rows = claude_choices(&env(dir.path()), None);
        assert_eq!(rows.len(), 11);
        // T105-002: the 5.6 models are listed, with their 1M window.
        assert_eq!(rows[0].id, "claude-subscription/claude-sonnet-5-6[1m]");
        assert_eq!(rows[0].context_window, 1_000_000);
        let opus = rows.iter().find(|r| r.shown() == "Opus 5.6").unwrap();
        assert_eq!(opus.context_window, 1_000_000);
        let rows = &rows[1..];
        assert_eq!(rows[0].id, "claude-subscription/claude-sonnet-5-5[1m]");
        assert_eq!(rows[0].context_window, 1_000_000);
        assert!(rows[0].reasoning);
        // UIB1: a person reads the model's name; the id and the aliases a config may use stay.
        assert_eq!(rows[0].shown(), "Sonnet 5.5");
        assert_eq!(rows[0].note, None);
        assert!(rows[0].answers_to("claude-subscription/sonnet"));
        assert!(rows[0].answers_to("claude-subscription/claude-sonnet-5-5"));
        assert!(!rows[1].answers_to("claude-subscription/sonnet"));
        let haiku45 = rows.iter().find(|r| r.shown() == "Haiku 4.5").unwrap();
        assert_eq!(haiku45.id, "claude-subscription/claude-haiku-4-5-20251001");
        assert!(haiku45.answers_to("claude-subscription/claude-haiku-4-5"));
        assert!(rows.iter().all(|r| !r.shown().contains('/')));
    }

    #[test]
    fn table_rows_are_named_by_their_last_segment() {
        let rows = model_choices(&hae_config::Config::default());
        let ultra = rows
            .iter()
            .find(|m| m.id == "nvidia/nemotron-3-ultra-550b-a55b")
            .unwrap();
        assert_eq!(ultra.shown(), "nemotron-3-ultra-550b-a55b");
        assert_eq!(short_name("plain"), "plain");
    }
}
