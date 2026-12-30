//! Team before there is a team (TS1, docs/design/V0.3.1.md §12): what the engine reads for the
//! start page, the plan (**Look**), the confirmed start or join, and the forge's collaborators.
//! The decisions and the shapes are `hae_team::start`'s; this module does the reads and writes.
//!
//! Reads for the start data are this machine's only (the repository's identity, the config, the
//! token files' presence and login, `git log`). A plan asks the team repository's host, as the
//! signed-in account, for the repository, the caller's role, and (through git) whether it is
//! empty or holds a team. A confirm re-plans, refuses a changed plan, then writes in the order
//! that loses least: the key and the clone, the one push, the config. Every text from git, the
//! forge or a roster is hostile: shown through `visible`, never as the product's own words.

use std::path::{Path, PathBuf};
use std::time::Duration;

use hae_config::Config;
use hae_forge::{Forge, ForgeError, ForgeRole, RepoSlug};
use hae_protocol::text::{safe_url, visible};
use hae_team::TeamPaths;
use hae_team::start::{
    Collaborator, Collaborators, Found, Host, Looked, Next, Reading, Reason, Refused, SignedIn,
    TeamDone, TeamPlan, TeamStart, Verb,
};

/// What one engine knows that the start verbs need.
pub struct Env<'a> {
    pub config: &'a Config,
    pub data_dir: &'a Path,
    pub project_root: &'a Path,
    /// The user's config file (`<config_dir>/hae.jsonc`), when there is a config folder.
    pub user_file: Option<PathBuf>,
}

impl Env<'_> {
    fn config_file(&self) -> String {
        self.user_file.as_deref().map_or_else(
            || "your user config".to_owned(),
            |p| hae_config::display_path(p, self.project_root),
        )
    }
}

/// How long one forge question may take.
const FORGE_DEADLINE: Duration = Duration::from_secs(10);
/// At most this many collaborators pages are read.
const COLLABORATOR_PAGES: u32 = 2;

/// The config's description of `host` (a repository id's host, never with a port) and the
/// name its forge entry and sign-in go by.
fn host_of(config: &Config, host: &str) -> (Host, String) {
    let github = host.eq_ignore_ascii_case("github.com");
    match hae_forge::host::for_repo_host(&config.forge, host) {
        Some((name, c)) => {
            let kind = c.kind.as_deref().map(str::to_ascii_lowercase);
            let shape = match kind.as_deref() {
                Some("gitea") => Host::Gitea {
                    entry: name.to_owned(),
                },
                Some("github") if github => Host::GitHub,
                Some("github") => Host::Enterprise,
                None if github => Host::GitHub,
                _ => Host::Unknown,
            };
            (shape, name.to_owned())
        }
        None if github => (Host::GitHub, "github.com".to_owned()),
        None => (Host::Unknown, host.to_ascii_lowercase()),
    }
}

/// A usable sign-in for `entry`: the PAT of `forge.<entry>.token_env` (its name), else a token
/// file neither refused nor expired past its refresh (its login). Nothing is sent.
fn signed_in(config: &Config, data_dir: &Path, entry: &str, host: &str) -> Option<SignedIn> {
    let forge = config.forge.get(entry);
    if hae_forge::auth::pat(forge).is_some() {
        return Some(SignedIn {
            account: None,
            token_env: forge.and_then(|f| f.token_env.clone()),
        });
    }
    let token = hae_forge::auth::load(data_dir, entry)?;
    let now = now();
    let expired = token.expires_at.is_some_and(|at| at <= now)
        && (token.refresh_token.is_none() || token.refresh_expires_at.is_some_and(|at| at <= now));
    (!token.refused && !expired).then(|| SignedIn {
        account: Some(format!(
            "acct:{}/{}",
            host.to_ascii_lowercase(),
            token.login
        )),
        token_env: None,
    })
}

/// `team.repository` is set and joined on this machine (a clone and an account).
fn joined(data_dir: &Path, remote: &str) -> bool {
    let paths = TeamPaths::new(data_dir, remote);
    paths.clone_dir().is_dir()
        && hae_team::state::State::load(&paths).is_ok_and(|s| s.account.is_some())
}

/// `/team` with no team open (§12.3, §12.4): local reads only.
pub fn start_data(env: &Env) -> TeamStart {
    let identity = hae_knowledge::extract::git::identity(env.project_root);
    let remote_host = identity
        .as_ref()
        .and_then(|i| i.remote.as_deref())
        .and_then(|r| r.split('/').next())
        .unwrap_or_default()
        .to_owned();
    let (host, entry) = host_of(env.config, &remote_host);
    let configured = (env.config.team.repository.as_deref())
        .filter(|r| !joined(env.data_dir, r))
        .map(safe_url);
    let reading = Reading {
        project: env
            .project_root
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
        identity: identity.map(|i| (i.repository, i.remote)),
        signed_in: signed_in(env.config, env.data_dir, &entry, &remote_host),
        host,
        configured,
        config_file: env.config_file(),
        authors: hae_knowledge::extract::git::authors(env.project_root).unwrap_or_default(),
    };
    hae_team::start::start(&reading)
}

/// Runs `f` on its own thread with its own runtime (a command runs on the engine's thread),
/// within [`FORGE_DEADLINE`]; `None` past it.
fn block<T: Send>(f: impl std::future::Future<Output = T> + Send) -> Option<T> {
    std::thread::scope(|s| {
        s.spawn(|| {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .ok()?;
            rt.block_on(async { tokio::time::timeout(FORGE_DEADLINE, f).await.ok() })
        })
        .join()
        .ok()
        .flatten()
    })
}

/// Makes this binary the team clone's `GIT_ASKPASS` for `remote` when it is `https` and a
/// token is held for its host (audit F13), with the host's `ca_file` as `GIT_SSL_CAINFO` (GT4);
/// otherwise the person's own git credentials only. The `hae` binary calls it for the configured
/// team; a plan and a confirm call it for the address they were given.
pub fn arm_askpass(remote: &str, config: &Config, data_dir: Option<&Path>) {
    let host = remote
        .strip_prefix("https://")
        .and_then(|r| r.split('/').next())
        .map(|a| a.rsplit('@').next().unwrap_or(a).to_ascii_lowercase());
    let askpass = host.map(|host| {
        let entry = config.forge.get(&host);
        let signed_in = hae_forge::auth::pat(entry).is_some()
            || data_dir
                .and_then(|d| hae_forge::auth::load(d, &host))
                .is_some_and(|t| !t.refused);
        let tickets = data_dir.map(|d| d.join(hae_forge::auth::AUTH_DIR).join("askpass"));
        let login = signed_in
            .then(|| std::env::current_exe().ok().zip(tickets))
            .flatten();
        hae_team::repo::Askpass {
            ca_file: entry
                .and_then(|c| c.ca_file.as_deref())
                .map(std::path::PathBuf::from),
            direct: hae_forge::host::rule(&host, entry).is_ok_and(|r| r.policy.lan),
            program: login.as_ref().map(|l| l.0.clone()),
            tickets: login.map(|l| l.1),
            host,
        }
    });
    // Only a host with a forge entry or a sign-in gets the helper; others keep git's defaults.
    hae_team::repo::set_askpass(
        askpass.filter(|a| a.program.is_some() || a.ca_file.is_some() || a.direct),
    );
}

fn role_name(role: ForgeRole) -> &'static str {
    match role {
        ForgeRole::Lead => "admin",
        ForgeRole::Member => "write",
        ForgeRole::Reader => "read",
        ForgeRole::None => "none",
    }
}

/// Where a person signs in to `host` (as shown): the page's place first.
fn sign_in_first(host: &str) -> String {
    format!(
        "Sign in to {host} first: web page, Settings › Team and forges › Sign in, or hae forge login {host}"
    )
}

/// The sentence for a forge failure: the product's, never the forge's words (T58-010).
fn forge_refusal(e: &ForgeError, host: &str) -> Refused {
    match e {
        ForgeError::NeedsLogin => Refused::new(Reason::NotSignedIn, sign_in_first(host)),
        ForgeError::Unsupported => Refused::new(
            Reason::UnsupportedForge,
            format!("Teams work on GitHub and on your own Gitea; {host} is neither here"),
        ),
        _ => Refused::new(
            Reason::Offline,
            format!("{host} did not answer; nothing was written: try again when it does"),
        ),
    }
}

/// The parts of a remote: its shown form, its `RepoSlug`, its host's shape and entry name.
struct Address {
    shown: String,
    slug: RepoSlug,
    host: Host,
    entry: String,
}

fn address(env: &Env, remote: &str) -> Result<Address, Refused> {
    let shown = safe_url(remote);
    // T59-003: the plan, its hash, the act and the config use one form of the remote, so one
    // that holds user info, a query or a fragment is refused; the text never repeats it.
    if !hae_protocol::text::url_secrets(remote).is_empty() {
        return Err(Refused::new(
            Reason::UnsupportedForge,
            format!(
                "{shown} must be the plain address: no user name, token, query or fragment in it (you sign in to a forge in Settings › Team and forges, or with hae forge login)"
            ),
        ));
    }
    let slug = hae_knowledge::normalize_remote(remote)
        .filter(|id| !id.starts_with("file/"))
        .and_then(|id| RepoSlug::parse(&id))
        .ok_or_else(|| {
            Refused::new(
                Reason::UnsupportedForge,
                format!("{shown} is not the address of a repository on a forge"),
            )
        })?;
    let (host, entry) = host_of(env.config, &slug.host);
    match host {
        Host::Enterprise => Err(Refused::new(
            Reason::Enterprise,
            "GitHub Enterprise is not supported for teams in 0.3.1",
        )),
        Host::Unknown => Err(Refused::new(
            Reason::UnsupportedForge,
            format!(
                "Teams work on GitHub and on your own Gitea. This repository is on {}; if it is your own Gitea, add it first in the web page: Settings › Team and forges › Add your own Gitea",
                visible(&slug.host)
            ),
        )),
        host => Ok(Address {
            shown,
            slug,
            host,
            entry,
        }),
    }
}

/// **Look** (§12.5): what is at `remote`, and the plan of `verb` there.
pub fn plan(env: &Env, verb: Verb, remote: &str, lead_keys: &[String]) -> TeamPlan {
    let shown = safe_url(remote);
    let bare = |blocked: Refused| TeamPlan {
        verb,
        repository: shown.clone(),
        account: String::new(),
        branch: None,
        found: Found::Missing,
        role: None,
        team: None,
        scope: None,
        steps: Vec::new(),
        not_done: Vec::new(),
        lead_keys: Vec::new(),
        blocked: Some(blocked),
        hash: None,
    };
    let a = match address(env, remote) {
        Ok(a) => a,
        Err(r) => return bare(r),
    };
    let host_shown = visible(&a.slug.host);
    let slug_shown = visible(&format!("{}/{}", a.slug.owner, a.slug.name));
    let adapter =
        match hae_forge::host::repo_adapter(&env.config.forge, &a.slug.host, Some(env.data_dir)) {
            Ok(f) => f,
            Err(e) => return bare(forge_refusal(&e, &host_shown)),
        };
    let account = match signed_in(env.config, env.data_dir, &a.entry, &a.slug.host) {
        Some(SignedIn {
            account: Some(account),
            ..
        }) => account,
        Some(_) => match block(adapter.whoami()) {
            Some(Ok(me)) => format!("acct:{}/{}", a.slug.host.to_ascii_lowercase(), me.login),
            Some(Err(e)) => return bare(forge_refusal(&e, &host_shown)),
            None => return bare(forge_refusal(&ForgeError::Offline, &host_shown)),
        },
        None => {
            return bare(Refused::new(
                Reason::NotSignedIn,
                sign_in_first(&visible(&a.entry)),
            ));
        }
    };
    let Ok((_, login)) = hae_team::repo::account_parts(&account) else {
        return bare(Refused::new(
            Reason::NotSignedIn,
            "the sign-in names no login",
        ));
    };
    let mut blocked = None;
    let mut branch = None;
    let mut role = None;
    let asked = block(async {
        let repo = adapter.repository(&a.slug).await;
        let role = match &repo {
            Ok(_) => Some(adapter.role(&a.slug, &login).await),
            Err(_) => None,
        };
        (repo, role)
    });
    let mut found = match asked {
        None => {
            blocked = Some(forge_refusal(&ForgeError::Offline, &host_shown));
            Found::Missing
        }
        Some((Err(ForgeError::NotFound), _)) => Found::Missing,
        Some((Err(ForgeError::Forbidden), _)) => Found::NoAccess,
        Some((Err(e), _)) => {
            blocked = Some(forge_refusal(&e, &host_shown));
            Found::Missing
        }
        Some((Ok(info), r)) => {
            branch = Some(visible(&info.default_branch)).filter(|b| !b.is_empty());
            if hae_team::repo::check_clone_size(info.size_kib, env.config.team.max_clone_mib)
                .is_err()
            {
                blocked = Some(Refused::new(
                    Reason::TooLarge,
                    format!(
                        "{slug_shown} is above team.max_clone_mib ({} MiB); not cloned",
                        env.config.team.max_clone_mib
                    ),
                ));
            }
            match r {
                Some(Ok(r)) => {
                    role = Some(role_name(r).to_owned());
                    if matches!(r, ForgeRole::Reader | ForgeRole::None) {
                        Found::NoAccess
                    } else {
                        Found::Empty
                    }
                }
                Some(Err(e)) => {
                    blocked = blocked.or(Some(forge_refusal(&e, &host_shown)));
                    Found::Missing
                }
                None => Found::Missing,
            }
        }
    };
    let mut team = None;
    if found == Found::Empty && blocked.is_none() {
        arm_askpass(remote, env.config, Some(env.data_dir));
        match hae_team::repo::probe(env.data_dir, remote) {
            Ok(p) if p.empty => {}
            Ok(p) => {
                branch = p.branch.as_deref().map(visible).or(branch);
                found = match &p.roster {
                    Some(r) => {
                        team = Some(hae_team::start::found_team(r));
                        Found::Team
                    }
                    None => Found::NotEmpty,
                };
            }
            Err(e) => blocked = Some(git_refusal(&e, &host_shown)),
        }
    }
    if found == Found::Empty {
        branch = None;
    }
    let scope = match (verb == Verb::Start).then(|| identity_now(env)) {
        Some(Ok(id)) => id.and_then(|i| i.remote.map(|_| i.repository)),
        // T134-009: not a plan with no scope, as if the project had no repository.
        Some(Err(slow)) => {
            blocked.get_or_insert(slow);
            None
        }
        None => None,
    };
    let configured = env.config.team.repository.as_deref();
    let same =
        |r: &str| hae_knowledge::normalize_remote(r) == hae_knowledge::normalize_remote(remote);
    hae_team::start::plan(&Looked {
        verb,
        repository: a.shown,
        slug: slug_shown,
        host: host_shown,
        account,
        found,
        role,
        branch,
        team,
        scope: scope.map(|s| visible(&s)),
        configured_here: configured.is_some_and(same),
        configured_other: configured.filter(|r| !same(r)).map(safe_url),
        key_exists: TeamPaths::new(env.data_dir, remote).publish_key().is_file(),
        config_file: env.config_file(),
        lead_keys: lead_keys.to_vec(),
        forge_vouches: a.host == Host::GitHub,
        blocked,
    })
}

/// A git failure as the product says it: offline, or the fixed sentence of its kind.
fn git_refusal(e: &hae_team::TeamError, host: &str) -> Refused {
    match e {
        hae_team::TeamError::Network { why, .. } => Refused::new(Reason::Offline, why.to_string()),
        _ => Refused::new(
            Reason::Offline,
            format!("git could not reach the repository on {host}; nothing was written"),
        ),
    }
}

/// What `--confirm` answers: the result, or the refusal.
pub enum Confirmed {
    Done(TeamDone),
    /// The forge write happened and the config could not be written: the result, and the
    /// refusal that says so (`config_failed`).
    DoneWithoutConfig(TeamDone, Refused),
    Refused(Refused),
}

/// `--confirm <hash>`: re-plans; refuses a blocked or changed plan; then the key and the
/// clone, the one push, the config (§12.2 item 6).
pub fn confirm(env: &Env, verb: Verb, remote: &str, lead_keys: &[String], hash: &str) -> Confirmed {
    let p = plan(env, verb, remote, lead_keys);
    // A blocked plan has no hash: a hash the person confirmed names a plan that changed.
    if p.hash.as_deref() != Some(hash) {
        let mut stale = Refused::new(
            Reason::StalePlan,
            "The repository or your setup changed since the plan was made: look again",
        );
        if let Some(blocked) = &p.blocked {
            stale.text = format!("{} ({})", stale.text, blocked.text);
        }
        return Confirmed::Refused(stale);
    }
    let Ok(a) = address(env, remote) else {
        return Confirmed::Refused(Refused::new(
            Reason::UnsupportedForge,
            "not a forge address",
        ));
    };
    let host = visible(&a.slug.host);
    let kind = match a.host {
        Host::Gitea { .. } => Some("gitea"),
        _ => None,
    };
    let team = TeamPaths::new(env.data_dir, remote);
    arm_askpass(remote, env.config, Some(env.data_dir));
    let push_refused = || {
        // T59-002: a refused start deletes its copy; a refused join keeps its clone.
        let machine = match verb {
            Verb::Start => "the key stays and is used again next time",
            Verb::Join => "the key and the copy stay; they are used again next time",
        };
        Refused::new(
            Reason::PushRefused,
            format!(
                "On {host}: nothing was written · On this machine: {machine} · Your settings: unchanged"
            ),
        )
    };
    let now = now();
    let lines = match verb {
        Verb::Start => {
            let scope = p.scope.clone().unwrap_or_default();
            let scope = (!scope.is_empty()).then(|| hae_team::Scope {
                organizations: Vec::new(),
                repositories: scope,
            });
            hae_team::repo::init_scoped(&team, &p.account, now, kind, scope)
        }
        Verb::Join => {
            let (_, login) = match hae_team::repo::account_parts(&p.account) {
                Ok(parts) => parts,
                Err(_) => return Confirmed::Refused(push_refused()),
            };
            if !lead_keys.is_empty() && hae_team::anchor_leads(&team, lead_keys).is_err() {
                return Confirmed::Refused(push_refused());
            }
            hae_team::repo::join(&team, &p.account, &login, now, kind)
        }
    };
    let lines = match lines {
        Ok(lines)
            if lines
                .first()
                .is_some_and(|l| l.starts_with("joined locally")) =>
        {
            return Confirmed::Refused(push_refused());
        }
        Ok(lines) => lines,
        Err(hae_team::TeamError::Offline) => {
            return Confirmed::Refused(Refused::new(
                Reason::Offline,
                format!("{host} could not be reached; nothing was written there"),
            ));
        }
        // T59-001: the push landed (or may have): never "nothing was written".
        Err(hae_team::TeamError::AfterPush(why)) => {
            let line = format!("/team join {}", a.shown);
            let done = TeamDone {
                verb,
                repository: a.shown.clone(),
                account: p.account.clone(),
                branch: String::new(),
                commit: String::new(),
                config_file: env.config_file(),
                config_written: false,
                next: vec![Next {
                    what: format!("The team exists on {host} (or may); to finish on this machine:"),
                    text: None,
                    copy: Some(line),
                    link: None,
                }],
            };
            let r = Refused::new(
                Reason::ConfigFailed,
                visible(&format!(
                    "The team exists on {host} · {why} · Your settings: unchanged"
                )),
            );
            return Confirmed::DoneWithoutConfig(done, r);
        }
        Err(hae_team::TeamError::Network { why, .. }) => {
            let mut r = push_refused();
            r.text = visible(&format!("{} · {why}", r.text));
            return Confirmed::Refused(r);
        }
        Err(_) => return Confirmed::Refused(push_refused()),
    };
    let clone = team.clone_dir();
    let commit = hae_team::repo::rev_parse(&clone, "HEAD").unwrap_or_default();
    let branch = hae_team::state::State::load(&team)
        .ok()
        .and_then(|s| s.branch)
        .unwrap_or_else(|| hae_team::repo::INIT_BRANCH.to_owned());
    let mut next: Vec<Next> = lines.iter().map(|l| Next::what(visible(l))).collect();
    if verb == Verb::Start {
        next.push(Next {
            what: format!(
                "Haecceity sends no invitation: on {host}, give each person write access to {}, then send them the address; they join from Team › Join, or with hae team join",
                visible(&format!("{}/{}", a.slug.owner, a.slug.name))
            ),
            text: None,
            copy: Some(a.shown.clone()),
            link: None,
        });
        next.push(Next {
            what: "The team covers this repository only; to widen it to the owner's repositories:"
                .to_owned(),
            text: None,
            copy: Some(format!(
                "hae team roster scope add {}/{}",
                visible(&a.slug.host),
                visible(&a.slug.owner)
            )),
            link: None,
        });
    }
    let mut done = TeamDone {
        verb,
        repository: a.shown.clone(),
        account: p.account.clone(),
        branch: visible(&branch),
        commit,
        config_file: env.config_file(),
        config_written: false,
        next,
    };
    let line = format!("\"team\": {{ \"repository\": \"{}\" }}", a.shown);
    if env.config.team.repository.as_deref() == Some(remote) {
        done.config_written = true;
        return Confirmed::Done(done);
    }
    let written = env.user_file.as_deref().map(|path| {
        hae_config::write::set_key(
            path,
            &["team", "repository"],
            &serde_json::Value::String(remote.to_owned()),
        )
    });
    match written {
        Some(Ok(_)) => {
            done.config_written = true;
            Confirmed::Done(done)
        }
        _ => {
            done.next.insert(
                0,
                Next {
                    what: format!(
                        "The team exists on {host}, and your settings file {} could not be written: add this line to it by hand",
                        done.config_file
                    ),
                    text: None,
                    copy: Some(line.clone()),
                    link: None,
                },
            );
            let r = Refused::new(
                Reason::ConfigFailed,
                format!(
                    "The team exists on {host}; your settings file {} could not be written. Add {line} by hand",
                    done.config_file
                ),
            );
            Confirmed::DoneWithoutConfig(done, r)
        }
    }
}

/// The project's identity; a slow git is said as one (T132-002, T134-009).
fn identity_now(env: &Env) -> Result<Option<hae_knowledge::extract::git::Identity>, Refused> {
    hae_knowledge::extract::git::identity_or_slow(env.project_root).map_err(|_| {
        let why = hae_team::packet::Refusal::GitSlow.to_string();
        Refused::new(Reason::Offline, why)
    })
}

/// `/team people --forge`: the working repository's collaborators, asked on the click only,
/// as the signed-in account; two pages at most, never kept.
pub fn collaborators(env: &Env) -> Result<Collaborators, Refused> {
    let id = identity_now(env)?.and_then(|i| i.remote).ok_or_else(|| {
        Refused::new(
            Reason::UnsupportedForge,
            "This folder's repository has no remote on a forge",
        )
    })?;
    let a = address(env, &format!("https://{id}"))?;
    let host = visible(&a.slug.host);
    if signed_in(env.config, env.data_dir, &a.entry, &a.slug.host).is_none() {
        return Err(Refused::new(
            Reason::NotSignedIn,
            sign_in_first(&visible(&a.entry)),
        ));
    }
    let adapter: std::sync::Arc<dyn Forge> =
        hae_forge::host::repo_adapter(&env.config.forge, &a.slug.host, Some(env.data_dir))
            .map_err(|e| forge_refusal(&e, &host))?;
    let pages = block(async {
        let mut out = Vec::new();
        let mut cursor = None;
        for _ in 0..COLLABORATOR_PAGES {
            let page = adapter.collaborators(&a.slug, cursor.take()).await?;
            out.extend(page.items);
            cursor = page.next;
            if cursor.is_none() {
                break;
            }
        }
        Ok::<_, ForgeError>((out, cursor.is_some()))
    });
    let (people, more) = match pages {
        None => return Err(forge_refusal(&ForgeError::Offline, &host)),
        Some(Err(ForgeError::Forbidden)) => {
            return Err(Refused::new(
                Reason::NoAccess,
                format!("{host} lists collaborators only to people with push access"),
            ));
        }
        Some(Err(e)) => return Err(forge_refusal(&e, &host)),
        Some(Ok(found)) => found,
    };
    let more = more || people.len() > hae_team::start::COLLABORATORS_MAX;
    let people = people
        .into_iter()
        .take(hae_team::start::COLLABORATORS_MAX)
        .map(|c| Collaborator {
            login: visible(
                &c.login
                    .chars()
                    .take(hae_team::start::LOGIN_MAX)
                    .collect::<String>(),
            ),
            role: c.role.as_deref().map(visible),
        })
        .collect();
    Ok(Collaborators {
        repository: visible(&id),
        people,
        more,
    })
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
