//! `hae team init|join|sync|status|publish|withdraw|rebuild|ontology|directive|roster|
//! rotate-key … [--json]` (docs/design/KNOWLEDGE-CORE-2.md §10.1; TK2): dispatched after the
//! config is loaded and before the API key, like `knowledge`; it never calls a model. TK6:
//! `init`/`join` ask the forge for the repository's size, `sync` runs the engine's sync (the
//! forge's signing keys and issues). The team is `team.repository` (the remote given to `init` and `join` until it
//! is set). `triage` and `card` come with the engine's commands (TK4).

use std::io::{BufRead, IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use clap::Subcommand;
use hae_config::LoadedConfig;
use hae_knowledge::{SqliteStore, store_dir};
use hae_protocol::text::{safe_url, visible};
use hae_team::packet::{self, Level, PacketInput};
use hae_team::state::State;
use hae_team::vocabulary::OntologyVerb;
use hae_team::*;

#[derive(Subcommand)]
pub enum TeamCommand {
    /// Create the team repository's layout (roster, vocabulary, README) with you as its lead.
    /// The remote must exist; prints your lead key's fingerprint for members.
    Init {
        remote: String,
        /// Your forge account: `github.com/<login>` (or `acct:github.com/<login>`).
        #[arg(long = "as", value_name = "ACCOUNT")]
        account: String,
        #[arg(long)]
        json: bool,
    },
    /// Clone the team repository, make this machine's publishing key and write your identity
    /// file. Prints the key to add to your forge account as a signing key.
    Join {
        remote: String,
        #[arg(long = "as", value_name = "ACCOUNT")]
        account: String,
        /// Your display name (≤ 60 characters); your login when absent.
        #[arg(long)]
        name: Option<String>,
        /// A lead key fingerprint you compared out of band (`SHA256:…`, printed by `init`):
        /// anchors the team's first roster when the forge does not vouch for it.
        #[arg(long = "lead-key", value_name = "FINGERPRINT")]
        lead_key: Vec<String>,
        #[arg(long)]
        json: bool,
    },
    /// Fetch, fast-forward, verify and apply the team's files to the team store.
    Sync {
        #[arg(long)]
        json: bool,
    },
    /// The team, your role, the last sync, pending publishes, withheld files.
    Status {
        /// Print `hae_team::TeamStatus` as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Build a session's work record from this project's knowledge store, show it, and publish
    /// it after you say yes (headless runs never publish by themselves).
    Publish {
        /// The session id (`hae sessions`).
        #[arg(long)]
        session: String,
        /// Publish without asking.
        #[arg(long)]
        yes: bool,
        /// Only print the packet exactly as it would leave.
        #[arg(long)]
        view: bool,
        #[arg(long)]
        json: bool,
    },
    /// Withdraw one of your packets: every reader's store expires its rows (it stays in git's
    /// history).
    Withdraw {
        packet: String,
        #[arg(long)]
        json: bool,
    },
    /// Drop the team store and apply every file of the clone again (no fetch).
    Rebuild {
        #[arg(long)]
        json: bool,
    },
    /// The team's shared vocabulary of concepts: a lead approves, renames, merges, retires and
    /// locks; anyone proposes.
    Ontology {
        #[command(subcommand)]
        verb: OntologyCommand,
        #[arg(long, global = true)]
        json: bool,
    },
    /// Directives: short signed decisions a lead writes; they reach every member's agent as one
    /// line each at the start of a turn.
    Directive {
        #[command(subcommand)]
        verb: DirectiveCommand,
        #[arg(long, global = true)]
        json: bool,
    },
    /// Roster edits (a lead's): vouch a member's key, add a lead, retire a lost key, the scope.
    Roster {
        #[command(subcommand)]
        verb: RosterCommand,
        #[arg(long, global = true)]
        json: bool,
    },
    /// Mark a member as left (a lead's): files they sign from now on are withheld.
    Remove {
        login: String,
        #[arg(long)]
        json: bool,
    },
    /// Make a new publishing key for this machine; the old one stays valid for what it signed.
    RotateKey {
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
pub enum OntologyCommand {
    /// A concept from a model topic (`topic:<slug>` or the label members' packets carry).
    Approve {
        topic: String,
    },
    New {
        label: String,
        definition: Option<String>,
    },
    Rename {
        slug: String,
        label: String,
    },
    /// `merge <a> <b>`: `a` retired into `b`.
    Merge {
        from: String,
        into: String,
    },
    Retire {
        slug: String,
    },
    Lock {
        slug: String,
    },
    Unlock {
        slug: String,
    },
    /// Anyone: a proposal the lead approves or rejects.
    Propose {
        label: String,
        definition: Option<String>,
    },
    Reject {
        proposal: String,
    },
}

#[derive(Subcommand)]
pub enum DirectiveCommand {
    /// Write, sign and push a directive.
    New {
        #[arg(long)]
        title: String,
        #[arg(long)]
        body: String,
        /// `team`, `repo:<host>/<owner>/<name>` or `concept:<slug>` (repeatable; `team` when
        /// absent).
        #[arg(long = "applies-to")]
        applies_to: Vec<String>,
        #[arg(long)]
        important: bool,
        #[arg(long = "valid-from")]
        valid_from: Option<String>,
        #[arg(long = "valid-to")]
        valid_to: Option<String>,
        #[arg(long)]
        supersedes: Option<String>,
    },
}

#[derive(Subcommand)]
pub enum RosterCommand {
    /// Vouch a member's publishing key (`SHA256:…`), for forges that do not list signing keys.
    Add {
        login: String,
        #[arg(long)]
        key: String,
    },
    /// Add a lead with their public key line (`ssh-ed25519 AAAA…`).
    AddLead {
        account: String,
        #[arg(long)]
        public: String,
    },
    /// Retire a lost key: files it signs from now on are withheld.
    RetireKey { fingerprint: String },
    /// Add or remove an organization (`github.com/acme`) or a repository
    /// (`repo:github.com/acme/billing`) of the team's scope: only sessions in a repository of
    /// the scope build work records, and the board mirrors the scope's issues.
    Scope {
        #[arg(value_parser = ["add", "remove"])]
        action: String,
        entry: String,
    },
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn account(text: &str) -> String {
    if text.starts_with("acct:") {
        text.to_owned()
    } else {
        format!("acct:{text}")
    }
}

fn data_dir() -> Result<PathBuf> {
    hae_config::data_dir().context("no data directory (set HOME or XDG_DATA_HOME)")
}

/// The configured team (`team.repository`).
fn configured(loaded: &LoadedConfig) -> Result<TeamPaths> {
    let Some(remote) = loaded.config.team.repository.as_deref() else {
        bail!("no team yet: start or join one in the web page (Team), or run `hae team join`");
    };
    Ok(TeamPaths::new(&data_dir()?, remote))
}

fn me(team: &TeamPaths) -> Result<String> {
    State::load(team)?
        .account
        .context("this machine has not joined the team: run `hae team join`")
}

fn team_store(team: &TeamPaths, now: u64) -> Result<SqliteStore> {
    let dir = team.store_dir();
    SqliteStore::open(&dir, &team.dir, now)
        .with_context(|| format!("opening the team store in {}", dir.display()))
}

fn lines(lines: &[String], json: bool) {
    if json {
        println!("{}", serde_json::json!({ "lines": lines }));
    } else {
        for line in lines {
            println!("{line}");
        }
    }
}

fn report(r: &SyncReport, json: bool) {
    if json {
        println!(
            "{}",
            serde_json::json!({
                "head": r.head, "applied": r.applied, "withheld": r.withheld,
                "offline": r.offline, "offline_reason": r.offline_reason, "new_directives": r.new_directives,
            })
        );
        return;
    }
    let head = r
        .head
        .as_deref()
        .map_or("nothing yet", |h| &h[..h.len().min(12)]);
    let offline = match (r.offline, &r.offline_reason) {
        (true, Some(why)) => format!(" (offline: {})", visible(why)),
        (true, None) => " (offline: the clone as it is)".to_owned(),
        _ => String::new(),
    };
    println!("synced {head}: {} files applied{offline}", r.applied);
    if r.new_directives > 0 {
        println!("{} new team directive(s)", r.new_directives);
    }
    for w in &r.withheld {
        println!(
            "withheld {} ({}): {}",
            visible(&w.file),
            visible(&w.login),
            visible(&w.reason)
        );
    }
}

fn outcome(o: &VerbOutcome, json: bool, done: &str) -> ExitCode {
    match o {
        VerbOutcome::Pushed { commit } => {
            if json {
                println!(
                    "{}",
                    serde_json::json!({"outcome": "pushed", "commit": commit})
                );
            } else {
                println!("{done} ({})", &commit[..commit.len().min(12)]);
            }
            ExitCode::SUCCESS
        }
        VerbOutcome::Queued { reason } => {
            if json {
                println!(
                    "{}",
                    serde_json::json!({"outcome": "queued", "reason": reason})
                );
            } else {
                println!("not pushed: {}; run it again later", visible(reason));
            }
            ExitCode::from(2)
        }
    }
}

/// Before `init` or `join` clone (audit F13): the https helper for `remote`, and a repository
/// the forge reports above `team.max_clone_mib` refused. The size is asked once with a 5 s
/// deadline; a forge that does not answer (offline, no adapter, a `file://` remote) is no
/// refusal.
fn before_clone(team: &TeamPaths, remote: &str, loaded: &LoadedConfig) -> Result<()> {
    crate::team_askpass(remote, &loaded.config);
    if team.clone_dir().join(".git").is_dir() {
        return Ok(());
    }
    repo::check_clone_size(
        clone_size_kib(remote, loaded),
        loaded.config.team.max_clone_mib,
    )?;
    Ok(())
}

/// `forge.<host>.kind` of the remote's host (its entry found with or without a port, GT4): the
/// wording `init` and `join` print.
fn forge_kind<'a>(remote: &str, loaded: &'a LoadedConfig) -> Option<&'a str> {
    let id = hae_knowledge::normalize_remote(remote)?;
    let host = id.split('/').next()?;
    hae_forge::host::for_repo_host(&loaded.config.forge, host)?
        .1
        .kind
        .as_deref()
}

/// The forge's size of the team repository in KiB, when it answers in 5 s.
fn clone_size_kib(remote: &str, loaded: &LoadedConfig) -> Option<u64> {
    let id = hae_knowledge::normalize_remote(remote)?;
    let slug = hae_forge::RepoSlug::parse(&format!("repo:{id}"))?;
    let forge =
        hae_forge::host::repo_adapter(&loaded.config.forge, &slug.host, data_dir().ok().as_deref())
            .ok()?;
    let handle = tokio::runtime::Handle::try_current().ok()?;
    let info = tokio::task::block_in_place(|| {
        handle.block_on(tokio::time::timeout(
            std::time::Duration::from_secs(5),
            forge.repository(&slug),
        ))
    });
    info.ok()?.ok()?.size_kib
}

pub fn run(command: TeamCommand, loaded: &LoadedConfig) -> Result<ExitCode> {
    let now = now();
    match command {
        TeamCommand::Init {
            remote,
            account: who,
            json,
        } => {
            let team = TeamPaths::new(&data_dir()?, &remote);
            before_clone(&team, &remote, loaded)?;
            let out = repo::init(&team, &account(&who), now, forge_kind(&remote, loaded))?;
            lines(&out, json);
            if !configure(loaded, &remote, json) {
                hint(loaded, &remote, json);
            }
        }
        TeamCommand::Join {
            remote,
            account: who,
            name,
            lead_key,
            json,
        } => {
            let team = TeamPaths::new(&data_dir()?, &remote);
            before_clone(&team, &remote, loaded)?;
            let who = account(&who);
            let (_, login) = repo::account_parts(&who)?;
            if !lead_key.is_empty() {
                let mut state = State::load(&team)?;
                for fp in lead_key {
                    if !fp.starts_with("SHA256:") {
                        bail!("--lead-key takes a SHA256:… fingerprint");
                    }
                    if !state.anchors.contains(&fp) {
                        state.anchors.push(fp);
                    }
                }
                state.save(&team)?;
            }
            let out = repo::join(
                &team,
                &who,
                name.as_deref().unwrap_or(&login),
                now,
                forge_kind(&remote, loaded),
            )?;
            lines(&out, json);
            hint(loaded, &remote, json);
        }
        TeamCommand::Sync { json } => {
            let team = configured(loaded)?;
            remember_config(&team, loaded)?;
            // The engine's path: the forge's signing keys, the sync, the outbox, the mirror.
            let real = hae_core::team::RepoTeam::open(
                &loaded.config.team,
                &data_dir()?,
                Some(&loaded.config),
            )
            .map(|t| t.with_project(&loaded.project_root));
            match real {
                Some(real) => {
                    let r = tokio::task::block_in_place(|| {
                        hae_core::team::TeamStore::sync(&real, now)
                    })?;
                    report(&r, json);
                }
                None => {
                    let store = team_store(&team, now)?;
                    report(&sync(&team, &store, now)?, json);
                }
            }
        }
        TeamCommand::Rebuild { json } => {
            let team = configured(loaded)?;
            remember_config(&team, loaded)?;
            let store = team_store(&team, now)?;
            report(&rebuild(&team, &store, now)?, json);
        }
        TeamCommand::Status { json } => {
            let status = status(loaded, now)?;
            if json {
                println!("{}", serde_json::to_string(&status)?);
            } else {
                print_status(&status);
            }
        }
        TeamCommand::Publish {
            session,
            yes,
            view,
            json,
        } => {
            return publish_session(loaded, &session, yes, view, json, now);
        }
        TeamCommand::Withdraw { packet, json } => {
            let team = configured(loaded)?;
            let o = run_verb(&team, &me(&team)?, &Verb::Withdraw { packet }, now)?;
            return Ok(outcome(&o, json, "withdrawn"));
        }
        TeamCommand::Ontology { verb, json } => {
            let verb = match verb {
                OntologyCommand::Approve { topic } => OntologyVerb::Approve { topic },
                OntologyCommand::New { label, definition } => {
                    OntologyVerb::New { label, definition }
                }
                OntologyCommand::Rename { slug, label } => OntologyVerb::Rename { slug, label },
                OntologyCommand::Merge { from, into } => OntologyVerb::Merge { from, into },
                OntologyCommand::Retire { slug } => OntologyVerb::Retire { slug },
                OntologyCommand::Lock { slug } => OntologyVerb::Lock { slug },
                OntologyCommand::Unlock { slug } => OntologyVerb::Unlock { slug },
                OntologyCommand::Propose { label, definition } => {
                    OntologyVerb::Propose { label, definition }
                }
                OntologyCommand::Reject { proposal } => OntologyVerb::Reject { proposal },
            };
            let team = configured(loaded)?;
            let o = run_verb(&team, &me(&team)?, &Verb::Ontology(verb), now)?;
            return Ok(outcome(&o, json, "vocabulary updated"));
        }
        TeamCommand::Directive {
            verb:
                DirectiveCommand::New {
                    title,
                    body,
                    applies_to,
                    important,
                    valid_from,
                    valid_to,
                    supersedes,
                },
            json,
        } => {
            let team = configured(loaded)?;
            let new = directive::NewDirective {
                title,
                body,
                applies_to: if applies_to.is_empty() {
                    vec!["team".into()]
                } else {
                    applies_to
                },
                priority: if important {
                    Priority::Important
                } else {
                    Priority::Normal
                },
                valid_from,
                valid_to,
                supersedes,
            };
            let o = run_verb(&team, &me(&team)?, &Verb::Directive(new), now)?;
            return Ok(outcome(&o, json, "directive published"));
        }
        TeamCommand::Roster { verb, json } => {
            let verb = match verb {
                RosterCommand::Add { login, key } => roster::RosterVerb::Add { login, key },
                RosterCommand::AddLead {
                    account: who,
                    public,
                } => {
                    let key = sign::PublicKey::from_openssh(public.trim()).map_err(|e| {
                        anyhow::anyhow!("--public is not an OpenSSH public key: {e}")
                    })?;
                    roster::RosterVerb::AddLead {
                        account: account(&who),
                        key: KeyEntry {
                            fingerprint: sign::fingerprint(&key),
                            public: Some(key.to_openssh()?),
                            since: now,
                            until: None,
                        },
                    }
                }
                RosterCommand::RetireKey { fingerprint } => {
                    roster::RosterVerb::RetireKey { fingerprint }
                }
                RosterCommand::Scope { action, entry } => roster::RosterVerb::Scope {
                    entry,
                    add: action == "add",
                },
            };
            let team = configured(loaded)?;
            let o = run_verb(&team, &me(&team)?, &Verb::Roster(verb), now)?;
            return Ok(outcome(&o, json, "roster updated"));
        }
        TeamCommand::Remove { login, json } => {
            let team = configured(loaded)?;
            let verb = Verb::Roster(roster::RosterVerb::Remove { login });
            let o = run_verb(&team, &me(&team)?, &verb, now)?;
            return Ok(outcome(&o, json, "marked as left"));
        }
        TeamCommand::RotateKey { json } => {
            let team = configured(loaded)?;
            let verb = Verb::Roster(roster::RosterVerb::RotateKey);
            let o = run_verb(&team, &me(&team)?, &verb, now)?;
            if let VerbOutcome::Pushed { .. } = o
                && let Some(key) = sign::load_key(&team.publish_key())?
                && !json
            {
                println!(
                    "your new publishing key ({}):",
                    sign::fingerprint(key.public_key())
                );
                println!("{}", key.public_key().to_openssh()?);
                println!(
                    "add it to your forge account as an SSH signing key, never as an authentication key"
                );
            }
            return Ok(outcome(&o, json, "key rotated"));
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// After `init` by a person at a terminal (a session's child is refused in `main`): writes
/// `team.repository` to the user config, as the page's start does, and says what it wrote. Only
/// when no team is configured: it never replaces one. `false`: the person adds the line.
fn configure(loaded: &LoadedConfig, remote: &str, json: bool) -> bool {
    use std::io::IsTerminal;
    let at_terminal = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    let Some(dir) = loaded.user_dir.as_deref() else {
        return false;
    };
    // An address holding a credential is not copied into a file.
    if json || !at_terminal || loaded.config.team.repository.is_some() || safe_url(remote) != remote
    {
        return false;
    }
    let path = hae_config::write::user_file(dir);
    let value = serde_json::Value::String(remote.to_owned());
    match hae_config::write::set_key(&path, &["team", "repository"], &value) {
        Ok(_) => {
            println!(
                "wrote `\"team\": {{\"repository\": \"{}\"}}` to {}; restart a running hae to use the team",
                visible(remote),
                visible(&path.display().to_string())
            );
            true
        }
        Err(e) => {
            println!("your user config was not written: {e}");
            false
        }
    }
}

/// After `init`/`join`: the one line that makes the other commands find the team.
fn hint(loaded: &LoadedConfig, remote: &str, json: bool) {
    if !json && loaded.config.team.repository.as_deref() != Some(remote) {
        println!(
            "set `\"team\": {{\"repository\": \"{}\"}}` in your settings file so hae uses this team",
            safe_url(remote)
        );
    }
}

/// The person's `team.*` numbers the sync reads (it takes no config).
fn remember_config(team: &TeamPaths, loaded: &LoadedConfig) -> Result<()> {
    let mut state = State::load(team)?;
    state.configure(&loaded.config.team);
    state.save(team)?;
    Ok(())
}

fn status(loaded: &LoadedConfig, now: u64) -> Result<TeamStatus> {
    let config = &loaded.config.team;
    let empty = TeamStatus {
        team: None,
        role: Role::None,
        account: None,
        publish: config.publish.clone(),
        level: config.level.clone(),
        last_sync: None,
        syncing: false,
        offline: false,
        merged: false,
        packets_published: 0,
        pending_publish: Vec::new(),
        outbox: 0,
        withheld: Vec::new(),
        directives: Vec::new(),
        unplanned: Vec::new(),
        evaluation: None,
        people: Vec::new(),
        repositories: Vec::new(),
    };
    let Some(remote) = config.repository.as_deref() else {
        return Ok(empty);
    };
    let team = TeamPaths::new(&data_dir()?, remote);
    let state = State::load(&team)?;
    let roster = state.roster.clone();
    // The engine's rule (one function): before a verified roster, no role yet.
    let role = match &roster {
        None => Role::None,
        r => views::role_of(r.as_ref(), state.account.as_deref()),
    };
    let outbox = std::fs::read_dir(team.outbox()).map_or(0, |d| d.count() as u64);
    let _ = now;
    Ok(TeamStatus {
        team: Some(TeamInfo {
            key: team.key(),
            name: roster.as_ref().map_or_else(String::new, |r| r.name.clone()),
            repository: safe_url(remote),
            organization: roster.as_ref().and_then(|r| r.organization.clone()),
            roster_version: roster.as_ref().map(|r| r.version),
            vocabulary_version: state.vocabulary_version,
        }),
        role,
        account: state.account.clone(),
        last_sync: state.last_sync,
        offline: state.offline,
        packets_published: state.published,
        outbox,
        withheld: state.withheld.clone(),
        people: views::people(roster.as_ref()),
        merged: state.merged,
        ..empty
    })
}

fn print_status(s: &TeamStatus) {
    let Some(team) = &s.team else {
        println!("no team yet");
        return;
    };
    let name = if team.name.is_empty() {
        "(roster not verified)"
    } else {
        &team.name
    };
    println!(
        "team        {} · {}",
        visible(name),
        visible(&team.repository)
    );
    println!("role        {:?}", s.role);
    println!(
        "account     {}",
        s.account.as_deref().map_or("not joined".into(), visible)
    );
    let publish = if s.publish == "auto" {
        "auto (publishes without asking)"
    } else {
        &s.publish
    };
    println!("publish     {publish} · level {}", s.level);
    match s.last_sync {
        Some(at) => println!(
            "last sync   {}{}",
            day_of(at),
            if s.offline { " (offline)" } else { "" }
        ),
        None => println!("last sync   never"),
    }
    println!("published   {} · outbox {}", s.packets_published, s.outbox);
    if s.merged {
        println!("history     {}", views::MERGED_NOTE);
    }
    for w in &s.withheld {
        println!(
            "withheld    {} ({}): {}",
            visible(&w.file),
            visible(&w.login),
            visible(&w.reason)
        );
    }
}

fn publish_session(
    loaded: &LoadedConfig,
    session: &str,
    yes: bool,
    view: bool,
    json: bool,
    now: u64,
) -> Result<ExitCode> {
    let config = &loaded.config.team;
    if config.publish == "off" {
        println!(
            "publishing is off (web page: Settings › Team and forges › At the end of a session): nothing is built"
        );
        return Ok(ExitCode::SUCCESS);
    }
    let team = configured(loaded)?;
    let author = me(&team)?;
    let key = sign::load_key(&team.publish_key())?
        .context("no publishing key on this machine: run `hae team join`")?;
    let fingerprint = sign::fingerprint(key.public_key());
    let data = data_dir()?;
    let root = &loaded.project_root;
    let project = SqliteStore::open(&store_dir(&data, root), root, now)
        .context("opening this project's knowledge store")?;
    let scope = build::roster(&team, now)?
        .map(|r| r.scope)
        .unwrap_or_default();
    let vocabulary = build::vocabulary(&team, now)?;
    let secrets = hae_core::commands::secrets_of(loaded);
    let input = PacketInput {
        session,
        team_hash: &team.hash,
        author: &author,
        key_fingerprint: &fingerprint,
        level: if config.level == "notes" {
            Level::Notes
        } else {
            Level::Work
        },
        redact: &config.redact,
        redact_labels: &config.redact_labels,
        secrets: &secrets,
        vocabulary: vocabulary.as_ref(),
        scope: &scope,
        now,
    };
    let built = packet::build(&project, &input);
    drop(project);
    let packet = match built {
        Ok(p) => p,
        Err(refusal @ (packet::Refusal::OutOfScope | packet::Refusal::Empty)) => {
            if json {
                println!(
                    "{}",
                    serde_json::json!({"outcome": "none", "reason": refusal.to_string()})
                );
            } else {
                println!("no packet: {refusal}");
            }
            return Ok(ExitCode::SUCCESS);
        }
        Err(refusal) => {
            if json {
                println!(
                    "{}",
                    serde_json::json!({"outcome": "refused", "reason": refusal.to_string()})
                );
            } else {
                println!("not published: {}", visible(&refusal.to_string()));
            }
            return Ok(ExitCode::FAILURE);
        }
    };
    if !json || view {
        print!("{}", packet::view(&packet));
    }
    if view {
        return Ok(ExitCode::SUCCESS);
    }
    if !yes {
        let stdin = std::io::stdin();
        if !stdin.is_terminal() {
            println!("not published: pass --yes to publish without a terminal");
            return Ok(ExitCode::FAILURE);
        }
        print!("publish this packet to the team? [y/N] ");
        std::io::stdout().flush()?;
        let mut answer = String::new();
        stdin.lock().read_line(&mut answer)?;
        if !matches!(answer.trim(), "y" | "Y" | "yes") {
            println!("not published");
            return Ok(ExitCode::SUCCESS);
        }
    }
    let o = publish(&team, &packet, now)?;
    let done = format!(
        "published {} ({} files{})",
        packet.id,
        packet.touched.len(),
        packet
            .cards
            .first()
            .map_or(String::new(), |c| format!(", {}", c.key))
    );
    Ok(outcome(&o, json, &done))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accounts_take_both_forms() {
        assert_eq!(account("github.com/alice"), "acct:github.com/alice");
        assert_eq!(account("acct:github.com/alice"), "acct:github.com/alice");
    }
}
