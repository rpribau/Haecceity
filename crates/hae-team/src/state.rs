//! `<data_dir>/team/<team hash>/state.json`: this machine's view of the team (TK2). Never shared.
//! The sync's bookkeeping (last applied commit, the accepted roster of the version chain, daily
//! counts, withheld files) and the person's local choices (anchors, distrusts, allows, mutes).
//! Fields this version does not know are kept (`other`), so TK4's additions survive a TK2 write.

use crate::{Roster, TeamPaths, Withheld};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// The default branch recorded at init or join (used when `origin/HEAD` is not set).
    pub branch: Option<String>,
    /// `acct:<host>/<login>` this machine publishes as.
    pub account: Option<String>,
    /// The commit whose files are applied to the team store.
    pub last_applied: Option<String>,
    /// The [`crate::build::ROWS`] the team store was filled with.
    pub rows: u32,
    /// Unix seconds of the last sync that reached the remote.
    pub last_sync: Option<u64>,
    pub offline: bool,
    /// The last accepted roster: the version chain's anchor for the next one (§5.2, audit F4).
    pub roster: Option<Roster>,
    /// The last verified identity file per login: it stands while a newer one does not verify.
    pub identities: BTreeMap<String, crate::Identity>,
    /// The highest verified vocabulary version.
    pub vocabulary_version: Option<u64>,
    /// That vocabulary, verified: verifying it again walks the whole history (T107-013).
    pub vocabulary: Option<crate::Vocabulary>,
    /// Lead key fingerprints this person accepted out of band (`join --lead-key`, the
    /// `team_key` trust item): the first roster's second anchor (§5.2).
    pub anchors: Vec<String>,
    /// The forge's signing keys per login (`SHA256:…`), cached by the caller of the adapter
    /// (route (a) of §3.5). TK2 never calls a forge.
    pub forge_keys: BTreeMap<String, Vec<String>>,
    /// Logins the forge names admin or maintainer of the team repository, read by the caller
    /// of the adapter (§8.1): with a forge-listed key, what anchors the first roster (T48-002).
    pub forge_leads: Vec<String>,
    /// Every key the forge listed per login at some sync (T48-004).
    pub forge_seen: BTreeMap<String, Vec<String>>,
    /// `<login> <fingerprint>` → the commit this reader had applied when it noticed the forge
    /// no longer lists that key: the key's end, unless the roster lists it (§3.5, T48-004).
    pub forge_ends: BTreeMap<String, String>,
    /// Per day, the last head this reader applied that day (the daily cap's days, T48-010).
    pub days: BTreeMap<String, String>,
    /// The head of this reader's first sync: packets it already held count by their stated
    /// day (T48-010).
    pub joined: Option<String>,
    /// Accounts whose files this person withholds (`/team distrust`, audit F14).
    pub distrusted: Vec<String>,
    /// Directive ids allowed despite a `suspicious` hit (`/team allow`).
    pub allowed: Vec<String>,
    /// Directive ids hidden for this person (`/team mute`).
    pub muted: Vec<String>,
    /// Files withheld at the last sync; retried at every sync (a later roster or anchor may
    /// verify them).
    pub withheld: Vec<Withheld>,
    /// Applied packets per `<login> <YYYY-MM-DD>` (the daily cap, audit F13).
    pub packets_per_day: BTreeMap<String, u32>,
    /// Records withdrawn by a signed line (T48-001, T48-009), or replaced by a later record of
    /// the same chat (T106-001), never applied again: `<login>/<packet id>`, `directive:<id>`,
    /// `card:<id>`.
    pub withdrawn: BTreeSet<String>,
    /// One chat, one record (T106-001): `<login> <session ref>` → its record files.
    pub records: BTreeMap<String, ChatRecords>,
    /// Contested claims this reader decided (T48-014), kept across rebuilds so that no later
    /// commit changes them: `id <packet id>` and `ses <session ref>` → the owning packet file,
    /// `card <id>` → the team card's owner account.
    pub claims: BTreeMap<String, String>,
    /// The team history holds a merge commit (T48-019): shown in `/team status` and the Team
    /// place ([`crate::views::MERGED_NOTE`]).
    pub merged: bool,
    /// `team.detail_days` and `team.max_packets_per_day` as the person configured them
    /// (`configure`); the defaults otherwise.
    pub detail_days: Option<u32>,
    pub max_packets_per_day: Option<u32>,
    /// Directives (`directive:<id>`) this store held before a rebuild cleared it: not new when
    /// they are applied again (T102-010).
    #[serde(skip)]
    pub known_directives: BTreeSet<String>,
    #[serde(flatten)]
    pub other: serde_json::Map<String, serde_json::Value>,
}

/// The record files of one chat of one person, by the commit that first held each.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatRecords {
    /// The one that stands for the chat; when it is withdrawn the chat's work is.
    pub newest: String,
    /// Since when the chat's work is in the repository.
    pub first: String,
}

impl State {
    pub fn load(team: &TeamPaths) -> crate::Result<State> {
        Self::load_at(&team.state())
    }

    pub fn load_at(path: &Path) -> crate::Result<State> {
        match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| crate::TeamError::Invalid(format!("{}: {e}", path.display()))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::default()),
            Err(source) => Err(crate::TeamError::Io {
                path: path.to_owned(),
                source,
            }),
        }
    }

    pub fn save(&self, team: &TeamPaths) -> crate::Result<()> {
        let path = team.state();
        let io = |source| crate::TeamError::Io {
            path: path.clone(),
            source,
        };
        std::fs::create_dir_all(&team.dir).map_err(io)?;
        let bytes = crate::repo::json_bytes(self)?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, bytes).map_err(io)?;
        std::fs::rename(&tmp, &path).map_err(io)
    }

    /// Record the person's `team.*` numbers the sync uses (it takes no config).
    pub fn configure(&mut self, config: &hae_config::TeamConfig) {
        self.detail_days = Some(config.detail_days);
        self.max_packets_per_day = Some(config.max_packets_per_day);
    }

    pub fn detail_days(&self) -> u32 {
        self.detail_days
            .unwrap_or(hae_config::TeamConfig::default().detail_days)
    }

    pub fn max_packets_per_day(&self) -> u32 {
        self.max_packets_per_day
            .unwrap_or(hae_config::TeamConfig::default().max_packets_per_day)
    }
}
