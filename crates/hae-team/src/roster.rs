//! The team: `team/roster.json` (+ `.sig`), signed by a lead (docs/design/KNOWLEDGE-CORE-2.md
//! §5.2, §8.1; audit F4, F5, F14). Types: TK0, FROZEN; the version chain, the first-roster
//! anchors and the verbs: TK2.

use crate::identity::KeyEntry;
use serde::{Deserialize, Serialize};

pub const ROSTER_FILE: &str = "team/roster.json";
/// The team's name (characters).
pub const NAME_MAX: usize = 60;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Roster {
    /// [`crate::FILE_VERSION`].
    pub v: u32,
    /// Monotonic: a roster is accepted only above the last accepted one, signed by a key that
    /// roster listed as a lead's (§5.2).
    pub version: u64,
    pub name: String,
    /// `org:<forge host>/<org>`, when the team belongs to one.
    #[serde(default)]
    pub organization: Option<String>,
    /// What publishes and what the adapter polls (audit F5).
    pub scope: Scope,
    pub leads: Vec<Member>,
    pub members: Vec<Member>,
    /// Team settings a lead decides; unknown keys are kept (§8.2 compatibility rule).
    #[serde(default)]
    pub policy: serde_json::Map<String, serde_json::Value>,
}

/// The repositories in the team's scope: every repository of `organizations` (`<host>/<owner>`)
/// and each of `repositories` (`repo:<repo id>`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scope {
    #[serde(default)]
    pub organizations: Vec<String>,
    #[serde(default)]
    pub repositories: Vec<String>,
}

impl Scope {
    /// `repo` (`repo:<host>/<owner>/<name>`) is in scope: listed, or its `<host>/<owner>` is.
    pub fn contains(&self, repo: &str) -> bool {
        let Some(id) = repo.strip_prefix("repo:") else {
            return false;
        };
        self.repositories.iter().any(|r| r == repo)
            || id.rsplit_once('/').is_some_and(|(owner, _)| {
                (self.organizations.iter()).any(|o| o.eq_ignore_ascii_case(owner))
            })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    /// `acct:<host>/<login>`.
    pub account: String,
    #[serde(default)]
    pub status: MemberStatus,
    /// Unix seconds: joined, or left when `status` is `left` (files signed after it withheld).
    pub since: u64,
    /// Keys the roster vouches for (route (b) of §3.5); a lead's always with `public`.
    #[serde(default)]
    pub keys: Vec<KeyEntry>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemberStatus {
    #[default]
    Active,
    Left,
}

/// Roster edits (§3.5, §8.1), run through [`crate::run_verb`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RosterVerb {
    /// A lead vouches a member's key (`hae team roster add <login> --key <fingerprint>`).
    Add { login: String, key: String },
    /// A lead adds another lead (its key with `public`).
    AddLead { account: String, key: KeyEntry },
    /// A lead marks a member `left` from now (`hae team remove <login>`).
    Remove { login: String },
    /// A lead retires a lost key (`until` = now).
    RetireKey { fingerprint: String },
    /// The person rotates this machine's key (`hae team rotate-key`).
    RotateKey,
    /// A lead adds (or removes) an organization (`<host>/<owner>`) or a repository
    /// (`repo:<host>/<owner>/<name>`) to the scope (`hae team roster scope add|remove`;
    /// TK6: `init` scopes the team repository's owner only).
    Scope { entry: String, add: bool },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_by_organization_or_repository() {
        let scope = Scope {
            organizations: vec!["github.com/acme".into()],
            repositories: vec!["repo:github.com/other/tool".into()],
        };
        assert!(scope.contains("repo:github.com/acme/billing"));
        assert!(scope.contains("repo:github.com/other/tool"));
        assert!(!scope.contains("repo:github.com/other/x"));
        assert!(!scope.contains("repo:local/0123456789abcdef"));
        assert!(!scope.contains("github.com/acme/billing"));
    }
}
