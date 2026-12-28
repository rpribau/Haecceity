//! Team before there is a team (TS1, docs/design/V0.3.1.md §12): the data `/team` answers with
//! no team open, the plan of `/team start|join … --plan`, its hash, and the result of a
//! `--confirm`. Shapes frozen for TS2 in `docs/design/notes/TS1.md`. Pure: the engine reads the
//! machine and the forge, this module decides the state and writes the steps. Every text from git,
//! a forge or a roster is hostile and passes `visible` before it lands here.

use hae_knowledge::extract::git::Authors;
use hae_protocol::text::visible;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The states of §12.3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartState {
    NoRepository,
    NoRemote,
    UnsupportedForge,
    Enterprise,
    NotSignedIn,
    Ready,
    Configured,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Github,
    Gitea,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedIn {
    /// `acct:<host>/<login>` from the token file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// The variable's name of `forge.<host>.token_env` (never its value).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_env: Option<String>,
}

/// `/team` with no team open: `{ "start": TeamStart }`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TeamStart {
    pub state: StartState,
    pub project: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<Kind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signed_in: Option<SignedIn>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sign_in: Option<String>,
    /// ST7c: the forge `sign_in` names, as the page signs in to it (`signin/start`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forge: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub configured: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggested: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_repository: Option<String>,
    pub config_file: String,
    pub authors: Authors,
}

/// How the config describes the working repository's host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Host {
    /// `github.com` (an entry of kind `github`, or none).
    GitHub,
    /// `forge.<entry>.kind` is `gitea`; `entry` is the config's name (with a port, when it has one).
    Gitea { entry: String },
    /// `kind: "github"` on another host.
    Enterprise,
    /// Any other host.
    Unknown,
}

/// What the engine read on this machine for the start data (no request leaves it).
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    /// The project folder's name.
    pub project: String,
    /// `extract::git::identity`'s `repository` (`repo:…`) and `remote` (`<host>/<owner>/<name>`);
    /// `None`: not a git repository.
    pub identity: Option<(String, Option<String>)>,
    pub host: Host,
    pub signed_in: Option<SignedIn>,
    /// `team.repository` through `safe_url`, when set and this machine never joined it.
    pub configured: Option<String>,
    pub config_file: String,
    pub authors: Authors,
}

/// The state rules of §12.3, one function over what the engine read.
pub fn start(r: &Reading) -> TeamStart {
    let mut out = TeamStart {
        state: StartState::NoRepository,
        project: visible(&r.project),
        repository: None,
        host: None,
        kind: None,
        signed_in: None,
        sign_in: None,
        forge: None,
        configured: r.configured.as_deref().map(visible),
        suggested: None,
        new_repository: None,
        config_file: r.config_file.clone(),
        authors: shown_authors(&r.authors),
    };
    let remote = match &r.identity {
        None => {
            out.state = configured_or(r, StartState::NoRepository);
            return out;
        }
        Some((_, None)) => {
            out.state = configured_or(r, StartState::NoRemote);
            return out;
        }
        Some((_, Some(remote))) => remote.clone(),
    };
    out.repository = Some(visible(&remote));
    let mut parts = remote.splitn(3, '/');
    let (host, owner) = (
        parts.next().unwrap_or_default().to_owned(),
        parts.next().unwrap_or_default().to_owned(),
    );
    out.host = Some(visible(&host));
    let (kind, web) = match &r.host {
        Host::GitHub => (Kind::Github, "github.com".to_owned()),
        Host::Gitea { entry } => (Kind::Gitea, entry.clone()),
        Host::Enterprise => {
            out.state = configured_or(r, StartState::Enterprise);
            return out;
        }
        Host::Unknown => {
            out.state = configured_or(r, StartState::UnsupportedForge);
            return out;
        }
    };
    out.kind = Some(kind);
    out.sign_in = Some(format!("hae forge login {}", visible(&web)));
    out.forge = Some(visible(&web));
    out.suggested = Some(format!(
        "https://{}/{}/team-knowledge",
        visible(&web),
        visible(&owner)
    ));
    out.new_repository = Some(match kind {
        Kind::Github => "https://github.com/new".to_owned(),
        Kind::Gitea => format!("https://{}/repo/create", visible(&web)),
    });
    out.signed_in = r.signed_in.clone().map(|s| SignedIn {
        account: s.account.as_deref().map(visible),
        token_env: s.token_env.as_deref().map(visible),
    });
    out.state = configured_or(
        r,
        if r.signed_in.is_some() {
            StartState::Ready
        } else {
            StartState::NotSignedIn
        },
    );
    out
}

fn configured_or(r: &Reading, state: StartState) -> StartState {
    if r.configured.is_some() {
        StartState::Configured
    } else {
        state
    }
}

/// Every name through `visible` (escaped, one line); the list's own caps were kept by the reader.
fn shown_authors(a: &Authors) -> Authors {
    let mut a = a.clone();
    for p in &mut a.people {
        p.name = visible(&p.name);
    }
    a
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verb {
    Start,
    Join,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Found {
    Empty,
    Team,
    NotEmpty,
    Missing,
    NoAccess,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Where {
    Machine,
    Forge,
    Config,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    #[serde(rename = "where")]
    pub place: Where,
    pub what: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
}

/// A team found at the address: its roster as read, **unverified**.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundTeam {
    pub name: String,
    pub leads: Vec<String>,
    pub members: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    StalePlan,
    Missing,
    NoAccess,
    NotEmpty,
    AlreadyTeam,
    NotATeam,
    TooLarge,
    UnsupportedForge,
    Enterprise,
    NotSignedIn,
    PushRefused,
    Offline,
    ConfigFailed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refused {
    pub reason: Reason,
    /// The sentence, escaped.
    pub text: String,
}

impl Refused {
    pub fn new(reason: Reason, text: impl AsRef<str>) -> Self {
        Self {
            reason,
            text: visible(text.as_ref()),
        }
    }
}

/// `/team start|join <remote> --plan`: `{ "plan": TeamPlan }`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TeamPlan {
    pub verb: Verb,
    pub repository: String,
    pub account: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    pub found: Found,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<FoundTeam>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<Vec<String>>,
    pub steps: Vec<Step>,
    pub not_done: Vec<String>,
    /// TS2 (additive): the `--lead-key` fingerprints the plan was made with, so a front that only
    /// has the reply (the terminal) confirms with the same words; absent when none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lead_keys: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked: Option<Refused>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
}

/// `sha256:<hex>` over every field of `plan` but `hash`, in the struct's own order (lists are
/// built in a fixed order, the leads sorted), so the order the engine read things in does not
/// change it.
pub fn plan_hash(plan: &TeamPlan) -> String {
    let mut p = plan.clone();
    p.hash = None;
    let bytes = serde_json::to_vec(&p).unwrap_or_default();
    format!("sha256:{:x}", Sha256::digest(&bytes))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Next {
    pub what: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

impl Next {
    pub fn what(what: impl Into<String>) -> Self {
        Self {
            what: what.into(),
            text: None,
            copy: None,
            link: None,
        }
    }
}

/// `--confirm <hash>` that did it: `{ "done": TeamDone }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamDone {
    pub verb: Verb,
    pub repository: String,
    pub account: String,
    pub branch: String,
    pub commit: String,
    pub config_file: String,
    pub config_written: bool,
    pub next: Vec<Next>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collaborator {
    pub login: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
}

/// `/team people --forge`: `{ "collaborators": Collaborators }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collaborators {
    pub repository: String,
    pub people: Vec<Collaborator>,
    pub more: bool,
}

/// The most collaborators listed, leads of a found team shown, and characters of a login.
pub const COLLABORATORS_MAX: usize = 200;
pub const LEADS_MAX: usize = 20;
pub const LOGIN_MAX: usize = 100;

fn cap(text: &str, n: usize) -> String {
    visible(&text.chars().take(n).collect::<String>())
}

/// A found team, as its roster names it: the name, the leads' logins (sorted, at most
/// [`LEADS_MAX`]), the active members' count.
pub fn found_team(roster: &crate::Roster) -> FoundTeam {
    let mut leads: Vec<String> = (roster.leads.iter())
        .filter(|m| m.status == crate::MemberStatus::Active)
        .map(|m| {
            let login = m.account.rsplit('/').next().unwrap_or(&m.account);
            cap(login, LOGIN_MAX)
        })
        .collect();
    leads.sort();
    leads.dedup();
    leads.truncate(LEADS_MAX);
    FoundTeam {
        name: cap(&roster.name, crate::roster::NAME_MAX),
        leads,
        members: (roster.members.iter())
            .filter(|m| m.status == crate::MemberStatus::Active)
            .count() as u32,
    }
}

/// What the engine learnt on **Look** for a plan.
#[derive(Debug, Clone, PartialEq)]
pub struct Looked {
    pub verb: Verb,
    /// The remote as typed, through `safe_url`.
    pub repository: String,
    /// `<owner>/<name>` and the host as shown.
    pub slug: String,
    pub host: String,
    pub account: String,
    pub found: Found,
    pub role: Option<String>,
    pub branch: Option<String>,
    pub team: Option<FoundTeam>,
    /// Start: the working repository (`repo:<id>`), the first roster's scope.
    pub scope: Option<String>,
    /// The config already names this address (a join leaves the config step out).
    pub configured_here: bool,
    /// The address the config names now (replaced by a start or a join).
    pub configured_other: Option<String>,
    /// A publishing key for this team exists on this machine.
    pub key_exists: bool,
    pub config_file: String,
    /// `--lead-key` fingerprints given to a join.
    pub lead_keys: Vec<String>,
    /// The forge vouches for a lead's key (GitHub's signing keys); Gitea does not.
    pub forge_vouches: bool,
    /// Something refused before the plan could be made (too large, offline, …).
    pub blocked: Option<Refused>,
}

/// The plan of §12.5 from what Look found, with its hash unless it is blocked.
pub fn plan(l: &Looked) -> TeamPlan {
    let login = l
        .account
        .rsplit('/')
        .next()
        .unwrap_or(&l.account)
        .to_owned();
    let mut steps = vec![
        Step {
            place: Where::Machine,
            what: if l.key_exists {
                "Your publishing key for this team, made earlier.".to_owned()
            } else {
                "A publishing key for signing team files (only you can read it; it never signs you in anywhere).".to_owned()
            },
            files: vec!["<data_dir>/team/<key>/publish.key".to_owned()],
        },
        Step {
            place: Where::Machine,
            what: "A copy of the team repository.".to_owned(),
            files: vec!["<data_dir>/team/<key>/repo/".to_owned()],
        },
    ];
    let branch = l
        .branch
        .clone()
        .unwrap_or_else(|| crate::repo::INIT_BRANCH.to_owned());
    let forge = match l.verb {
        Verb::Start => Step {
            place: Where::Forge,
            what: format!(
                "On {}, in {}, as {}: one commit `hae team init` pushed to {branch}: the team {}, you as its lead, its scope {}; an empty vocabulary; your login and your key's public half; a README.",
                l.host,
                l.slug,
                visible(&login),
                visible(l.slug.rsplit('/').next().unwrap_or_default()),
                l.scope
                    .as_deref()
                    .map_or_else(|| "the owner's repositories".to_owned(), visible),
            ),
            files: vec![
                crate::roster::ROSTER_FILE.to_owned(),
                format!("{}{}", crate::roster::ROSTER_FILE, crate::sign::SIG_SUFFIX),
                crate::vocabulary::VOCABULARY_FILE.to_owned(),
                format!(
                    "{}{}",
                    crate::vocabulary::VOCABULARY_FILE,
                    crate::sign::SIG_SUFFIX
                ),
                format!(
                    "people/{}/{}",
                    visible(&login),
                    crate::identity::IDENTITY_FILE
                ),
                format!(
                    "people/{}/{}{}",
                    visible(&login),
                    crate::identity::IDENTITY_FILE,
                    crate::sign::SIG_SUFFIX
                ),
                "README.md".to_owned(),
            ],
        },
        Verb::Join => Step {
            place: Where::Forge,
            what: format!(
                "On {}, in {}, as {}: one commit `hae team join` pushed to {branch}: your login and your key's public half. The lead's key is trusted {}.",
                l.host,
                l.slug,
                visible(&login),
                if !l.lead_keys.is_empty() {
                    "by the fingerprint you typed"
                } else if l.forge_vouches {
                    "by the forge (the lead's signing keys)"
                } else {
                    "by one approval in Review"
                }
            ),
            files: vec![
                format!(
                    "people/{}/{}",
                    visible(&login),
                    crate::identity::IDENTITY_FILE
                ),
                format!(
                    "people/{}/{}{}",
                    visible(&login),
                    crate::identity::IDENTITY_FILE,
                    crate::sign::SIG_SUFFIX
                ),
            ],
        },
    };
    steps.push(forge);
    if !(l.verb == Verb::Join && l.configured_here) {
        steps.push(Step {
            place: Where::Config,
            what: match &l.configured_other {
                Some(old) => format!(
                    "Your settings will name this team, in place of {} (one team per person).",
                    visible(old)
                ),
                None => "Your settings will name this team.".to_owned(),
            },
            files: vec![l.config_file.clone()],
        });
    }
    let mut not_done = vec![
        "Nobody is invited or given access.".to_owned(),
        "No branch protection is changed.".to_owned(),
        "No key is added to your account.".to_owned(),
        "Nothing about your sessions is published (each work record still asks).".to_owned(),
    ];
    if l.verb == Verb::Start {
        not_done.push(
            "It cannot be undone from here: the commit stays in the team repository's history."
                .to_owned(),
        );
    }
    let blocked = l.blocked.clone().or_else(|| match (l.verb, l.found) {
        (_, Found::Missing) => Some(Refused::new(
            Reason::Missing,
            format!(
                "{} has no repository {} that {login} can see",
                l.host, l.slug
            ),
        )),
        (_, Found::NoAccess) => Some(Refused::new(
            Reason::NoAccess,
            "you need write access to start or join",
        )),
        (Verb::Start, Found::Team) => Some(Refused::new(
            Reason::AlreadyTeam,
            "This repository already holds a team; join it instead",
        )),
        (Verb::Start, Found::NotEmpty) => Some(Refused::new(
            Reason::NotEmpty,
            "This repository holds files and no team: a team needs an empty repository",
        )),
        (Verb::Join, Found::Empty | Found::NotEmpty) => Some(Refused::new(
            Reason::NotATeam,
            "This repository holds no team: a lead starts it first",
        )),
        _ => None,
    });
    let mut out = TeamPlan {
        verb: l.verb,
        repository: l.repository.clone(),
        account: visible(&l.account),
        branch: l.branch.clone(),
        found: l.found,
        role: l.role.clone(),
        team: l.team.clone(),
        scope: (l.verb == Verb::Start).then(|| l.scope.iter().cloned().collect()),
        steps,
        not_done,
        lead_keys: l.lead_keys.iter().map(|k| visible(k)).collect(),
        blocked,
        hash: None,
    };
    if out.blocked.is_none() {
        out.hash = Some(plan_hash(&out));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_is_escaped() {
        let r = Refused::new(Reason::Offline, "a\nb\u{202e}");
        assert_eq!(r.text, "a\\nb\\u{202e}");
    }
}
