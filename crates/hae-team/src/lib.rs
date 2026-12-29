//! The team knowledge core (docs/design/KNOWLEDGE-CORE-2.md §5 to §8): the files of the team
//! knowledge repository (packets, identity, roster, vocabulary, directives, card lines), their
//! signatures, the repository's `git` commands, the proposer and the kanban.
//!
//! TK0 landed the contract: every type, constant and signature below compiles and is FROZEN for
//! the wave (TK2 and TK4 fill bodies marked `STUB (TK0)`, they do not change shapes; a contract
//! found wrong is a question to the coordinator). Owners: TK2 everything but `proposer.rs` and
//! `kanban.rs` (TK4). `views.rs` (the `--json` shapes TK5 draws) is frozen for everyone.

pub mod build;
pub mod cards;
pub mod chat;
pub mod directive;
pub mod export;
mod history;
pub mod identity;
pub mod kanban;
pub mod packet;
pub mod proposer;
pub mod repo;
pub mod roster;
pub mod sign;
pub mod start;
pub mod state;
pub mod views;
pub mod vocabulary;

pub use cards::{CardFile, CardLine, CardLineKind, Withdrawn};
pub use chat::{ChatPiece, PIECE_MAX_BYTES};
pub use directive::{Directive, DirectiveFront, Priority};
pub use identity::{Identity, KeyEntry};
pub use packet::{Packet, PacketInput, Refusal};
pub use roster::{Member, MemberStatus, Roster, Scope};
pub use views::*;
pub use vocabulary::{Concept, ConceptProposal, ConceptStatus, Vocabulary};

use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Every file of the team repository carries this `v` (bumped only with a migration of readers).
pub const FILE_VERSION: u32 = 1;
/// The two lists of what is never published, as Settings › Team and forges names them.
pub(crate) const NEVER_FILES: &str = "Never published: files, the pattern";
pub(crate) const NEVER_WORDS: &str = "Never published: words, the pattern";

/// Why a team operation failed. `Failed` never carries a token or a URL with credentials.
#[derive(Debug, thiserror::Error)]
pub enum TeamError {
    /// A body TK0 left for its package (`STUB (TK0)`).
    #[error("not built yet ({0})")]
    Stub(&'static str),
    /// No team is configured (`team.repository`).
    #[error("no team is configured")]
    NoTeam,
    /// The network or the forge was not reachable; not an error for a sync (§5.5).
    #[error("offline")]
    Offline,
    /// A `git` command failed (its first line of stderr, scrubbed).
    #[error("git: {0}")]
    Git(String),
    /// A network `git` command failed for a reason the person must fix. The text is the product's
    /// sentence for that kind, never the forge's words (T58-010).
    #[error("{git}: {why}")]
    Network { git: &'static str, why: repo::Why },
    /// T59-001: the forge has (or may have) the team's first commit, and a step after the push
    /// failed. Never "nothing was written".
    #[error("{0}")]
    AfterPush(String),
    /// A file or packet is malformed or above a cap.
    #[error("{0}")]
    Invalid(String),
    /// A signature does not verify against a vouched key (§3.5): the file is withheld.
    #[error("unverified ({login}, {file})")]
    Unverified { login: String, file: String },
    #[error(transparent)]
    Knowledge(#[from] hae_knowledge::KnowledgeError),
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

pub type Result<T> = std::result::Result<T, TeamError>;

/// The team hash (§3.1): the first 16 hex digits of SHA-256 of the normalised remote of the team
/// knowledge repository ([`hae_knowledge::normalize_remote`]; the trimmed text when it does
/// not normalise). Keys `team:<team hash>` and the folder `<data_dir>/team/<team hash>/`.
pub fn team_hash(remote: &str) -> String {
    let id = hae_knowledge::normalize_remote(remote).unwrap_or_else(|| remote.trim().into());
    format!("{:x}", Sha256::digest(id.as_bytes()))[..16].to_owned()
}

/// The file name of a team's private publishing key, `<data_dir>/team/<team hash>/publish.key`.
pub const PUBLISH_KEY: &str = "publish.key";

/// `<data_dir>/team`: the folder the `team_file` forced ask protects (§10.4, T15).
pub fn team_root(data_dir: &Path) -> PathBuf {
    data_dir.join("team")
}

/// `true` when `path` (absolute) is inside `<data_dir>/team`, compared lexically after removing
/// `.` and `..` (the caller canonicalises what it can, as for `knowledge_file`).
pub fn is_team_path(data_dir: &Path, path: &Path) -> bool {
    fn normal(p: &Path) -> PathBuf {
        let mut out = PathBuf::new();
        for c in p.components() {
            match c {
                std::path::Component::CurDir => {}
                std::path::Component::ParentDir => {
                    out.pop();
                }
                c => out.push(c),
            }
        }
        out
    }
    normal(path).starts_with(normal(&team_root(data_dir)))
}

/// Where one team lives on this machine (§3.1, §3.5, §7.3): every path TK2 and TK4 share.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamPaths {
    /// The remote as configured (`team.repository`).
    pub remote: String,
    pub hash: String,
    /// `<data_dir>/team/<team hash>/`.
    pub dir: PathBuf,
}

impl TeamPaths {
    pub fn new(data_dir: &Path, remote: &str) -> Self {
        let hash = team_hash(remote);
        Self {
            remote: remote.to_owned(),
            dir: team_root(data_dir).join(&hash),
            hash,
        }
    }

    /// `team:<team hash>`, the `Team` node's key.
    pub fn key(&self) -> String {
        format!("team:{}", self.hash)
    }

    /// The clone (`repo/`); never inside a project (T15).
    pub fn clone_dir(&self) -> PathBuf {
        self.dir.join("repo")
    }

    /// The team store (`team.sqlite` in this folder; a `SqliteStore` names its file
    /// `core.sqlite`, so the store folder is `store/`).
    pub fn store_dir(&self) -> PathBuf {
        self.dir.join("store")
    }

    /// The private half of this machine's publishing key (0600).
    pub fn publish_key(&self) -> PathBuf {
        self.dir.join(PUBLISH_KEY)
    }

    /// Queued forge writes and packets whose push failed (§5.2, §7.3).
    pub fn outbox(&self) -> PathBuf {
        self.dir.join("outbox")
    }

    /// Local state (last applied commit, mutes, allows, distrusts, pending publishes).
    pub fn state(&self) -> PathBuf {
        self.dir.join("state.json")
    }
}

/// A Haecceity role (§8.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Lead,
    Member,
    Reader,
    None,
}

/// One semantic operation on the team repository (§5.2 "Conflicts", §7.2, §8.2, §8.3, §3.5),
/// run as fetch → apply to the fresh file → bump `version` → sign → commit → push, retried on a
/// non-fast-forward (three times, then reported; audit F11). The CLI (TK2) and the engine's
/// commands (TK4) both go through [`run_verb`].
#[derive(Debug, Clone, PartialEq)]
pub enum Verb {
    /// §8.2: a lead's vocabulary edit, or anyone's `propose`.
    Ontology(vocabulary::OntologyVerb),
    /// §8.3: a lead's new directive.
    Directive(directive::NewDirective),
    /// §6.3, §7.2: a link or pin line in the author's `cards.<key8>.jsonl`.
    Card(cards::CardLine),
    /// §3.5, §8.1: roster edits (lead) and key rotation (the person).
    Roster(roster::RosterVerb),
    /// §5.4: a withdrawn packet.
    Withdraw { packet: String },
    /// CHATS-IN-ONTOLOGY.md §7.3: a team-only card the person wrote (`cards/<id>.json`), built
    /// by [`cards::build_card`]. CH1 the variant; CH4 the arm.
    TeamCard(CardFile),
    /// CHATS-IN-ONTOLOGY.md §8.3: a piece of a chat the person chose, built by
    /// [`chat::build_piece`]. CH1 the variant; CH8 the arm.
    ChatPiece(ChatPiece),
}

/// What [`run_verb`] did: the commit, or the queue when the push did not go through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerbOutcome {
    Pushed { commit: String },
    Queued { reason: String },
}

/// Run `verb` as `author` with this machine's publishing key: fetch, apply the verb to the
/// fresh file, bump its `version`, sign, commit, push, repeated on a new head after a refused
/// push (audit F11). A lead's verb is refused unless `author` is an active lead whose key is
/// this machine's in the roster at the head. `Queued` changes nothing anywhere: the verb is
/// re-runnable as it stands.
pub fn run_verb(team: &TeamPaths, author: &str, verb: &Verb, now: u64) -> Result<VerbOutcome> {
    let key = sign::load_key(&team.publish_key())?
        .ok_or_else(|| TeamError::Invalid("no publishing key: run `hae team join` first".into()))?;
    let fp = sign::fingerprint(key.public_key());
    let (host, login) = repo::account_parts(author)?;
    let today = day_of(now);
    let clone = team.clone_dir();
    let read = |head: &str, path: &str| repo::show(&clone, head, path).ok();
    let lead_check = |head: &str| -> Result<Roster> {
        let roster: Roster = read(head, roster::ROSTER_FILE)
            .and_then(|b| serde_json::from_slice(&b).ok())
            .ok_or_else(|| TeamError::Invalid("the repository has no readable roster".into()))?;
        let lead = (roster.leads.iter()).any(|l| {
            l.account == author
                && l.status == MemberStatus::Active
                && l.keys
                    .iter()
                    .any(|k| k.fingerprint == fp && k.valid_at(now))
        });
        if !lead {
            return Err(TeamError::Invalid(format!(
                "{} is not a lead with this machine's key; only a lead may do this",
                hae_protocol::text::visible(author)
            )));
        }
        Ok(roster)
    };
    // A new key for `rotate-key`, made once so every retry signs the same file.
    let rotated = match verb {
        Verb::Roster(roster::RosterVerb::RotateKey) => Some(sign::generate()?),
        _ => None,
    };
    let message = format!("hae team: {}", verb_name(verb));
    let outcome = repo::write_with_retry(team, &message, |clone, head| {
        let mut paths = Vec::new();
        match verb {
            Verb::Withdraw { packet } => {
                // One's own packet or a team card (its creator's, T48-015), or any record for a
                // lead (T48-001; readers check the same). A record removed by hand is still one
                // (T48-009). T98-001: an id no record has withdraws nothing.
                let packet = packet.strip_prefix("directive:").unwrap_or(packet);
                // A team card's key, as `/card new` shows it (T119-004); an issue's is left whole.
                let packet = (packet.strip_prefix("card:"))
                    .and_then(|card| card.split_once('/'))
                    .map(|(_, id)| id)
                    .filter(|id| !id.contains(['/', '#']))
                    .unwrap_or(packet);
                let files = build::Reader::open(clone, head)?.files;
                let named = |f: &String| match build::classify(f) {
                    Some(build::Kind::Packet { id, .. } | build::Kind::ChatPiece { id, .. }) => {
                        (id == packet).then(|| f.starts_with(&format!("people/{login}/")))
                    }
                    Some(build::Kind::TeamCard { id }) => (id == packet).then_some(true),
                    Some(build::Kind::Directive { id }) => (id == packet).then_some(false),
                    _ => None,
                };
                let found: Vec<bool> = files.iter().filter_map(named).collect();
                let name = hae_protocol::text::visible(packet);
                if found.is_empty() {
                    return Err(TeamError::Invalid(format!(
                        "nothing withdrawn: the team repository has no record {name}"
                    )));
                }
                // T106-001: the word is about the chat, so its replaced records go with it, also
                // for a reader that shows each of them.
                let file = files.iter().find(|f| {
                    matches!(build::classify(f), Some(build::Kind::Packet { id, .. }) if id == packet)
                });
                let owner = file.and_then(|f| f.split('/').nth(1)).unwrap_or_default();
                let of = file
                    .and_then(|f| read(head, f))
                    .and_then(|b| serde_json::from_slice::<Packet>(&b).ok())
                    .map(|p| p.session.reference);
                let state = state::State::load(team)?;
                let gone = |k: &String| k.rsplit(['/', ':']).next() == Some(packet);
                if state.withdrawn.iter().any(gone) {
                    let newest = (of.as_ref())
                        .and_then(|r| state.records.get(&format!("{owner} {r}")))
                        .and_then(|c| build::classify(&c.newest));
                    return Err(TeamError::Invalid(match newest {
                        Some(build::Kind::Packet { id, .. })
                            if id != packet
                                && !state.withdrawn.contains(&format!("{owner}/{id}")) =>
                        {
                            format!(
                                "{name} was replaced when its chat was published again: withdraw \
                                 {id}, the record that stands"
                            )
                        }
                        _ => format!("{name} is already withdrawn"),
                    }));
                }
                if !found.contains(&true) {
                    lead_check(head).map_err(|_| {
                        TeamError::Invalid(format!(
                            "{name} is not one of your packets; only a lead withdraws another record"
                        ))
                    })?;
                }
                let mut ids = match &of {
                    Some(r) => build::same_chat(clone, head, owner, r)?,
                    None => Vec::new(),
                };
                ids.retain(|id| id != packet);
                ids.push(packet.to_owned());
                withdraw_lines(clone, head, &login, &ids, now, &key, &mut paths)?;
            }
            Verb::Card(line) => {
                if line.by != author {
                    return Err(TeamError::Invalid(
                        "a card line is signed by the person who pressed the key".into(),
                    ));
                }
                let key8 = KeyEntry {
                    fingerprint: fp.clone(),
                    public: None,
                    since: 0,
                    until: None,
                }
                .key8();
                let path = format!("people/{login}/{}", cards::cards_file(&key8));
                let text =
                    serde_json::to_string(line).map_err(|e| TeamError::Invalid(e.to_string()))?;
                append_line(clone, head, &path, &text, &key, &mut paths)?;
            }
            Verb::Ontology(vocabulary::OntologyVerb::Propose { label, definition }) => {
                let label = label.trim();
                if label.is_empty() || label.chars().count() > vocabulary::LABEL_MAX {
                    return Err(TeamError::Invalid(format!(
                        "a label is 1 to {} characters",
                        vocabulary::LABEL_MAX
                    )));
                }
                let proposal = ConceptProposal {
                    v: FILE_VERSION,
                    id: uuid::Uuid::now_v7().to_string(),
                    label: label.to_owned(),
                    definition: definition
                        .clone()
                        .map(|d| d.chars().take(vocabulary::DEFINITION_MAX).collect()),
                    author: author.to_owned(),
                    created: rfc3339(now),
                    topic: None,
                };
                let path = format!("{}/{}.json", vocabulary::PROPOSALS_DIR, proposal.id);
                repo::write_signed(
                    clone,
                    &path,
                    &repo::json_bytes(&proposal)?,
                    &key,
                    &mut paths,
                )?;
            }
            Verb::Ontology(vocabulary::OntologyVerb::Reject { proposal }) => {
                lead_check(head)?;
                let path = format!("{}/{proposal}.json", vocabulary::PROPOSALS_DIR);
                if read(head, &path).is_none() {
                    return Err(TeamError::Invalid(format!("no proposal {proposal}")));
                }
                for p in [path.clone(), format!("{path}{}", sign::SIG_SUFFIX)] {
                    let _ = std::fs::remove_file(clone.join(&p));
                    paths.push(p);
                }
            }
            Verb::Ontology(v) => {
                lead_check(head)?;
                let mut vocab = read(head, vocabulary::VOCABULARY_FILE)
                    .and_then(|b| serde_json::from_slice::<Vocabulary>(&b).ok())
                    .unwrap_or_else(Vocabulary::empty);
                vocab.apply(v, author, &today)?;
                repo::write_signed(
                    clone,
                    vocabulary::VOCABULARY_FILE,
                    &repo::json_bytes(&vocab)?,
                    &key,
                    &mut paths,
                )?;
            }
            Verb::Directive(new) => {
                lead_check(head)?;
                let d = Directive {
                    front: DirectiveFront {
                        id: uuid::Uuid::now_v7().to_string(),
                        title: new.title.trim().to_owned(),
                        author: author.to_owned(),
                        created: rfc3339(now),
                        valid_from: new.valid_from.clone().unwrap_or_else(|| today.clone()),
                        valid_to: new.valid_to.clone(),
                        applies_to: new.applies_to.clone(),
                        priority: new.priority,
                        supersedes: (new.supersedes.as_deref())
                            .map(|s| s.strip_prefix("directive:").unwrap_or(s).to_owned()),
                    },
                    body: new.body.trim().to_owned(),
                };
                // T98-002: replacing a directive that is not there replaces nothing.
                if let Some(old) = &d.front.supersedes
                    && read(head, &format!("{}/{old}.md", directive::DIRECTIVES_DIR)).is_none()
                {
                    return Err(TeamError::Invalid(format!(
                        "the team repository has no directive {} to replace",
                        hae_protocol::text::visible(old)
                    )));
                }
                // T98-008: every reader withholds such a text, so it is refused before signing.
                for (what, text) in [("title", &d.front.title), ("body", &d.body)] {
                    if let Some(why) = hae_protocol::text::suspicious(text) {
                        return Err(TeamError::Invalid(format!(
                            "not published: every member's hae would withhold it, the {what} holds {why}; \
                             write it another way"
                        )));
                    }
                }
                let text = directive::render(&d);
                // What a reader will parse: the caps and shape are checked before signing.
                directive::parse(&text)?;
                let path = format!("{}/{}.md", directive::DIRECTIVES_DIR, d.front.id);
                repo::write_signed(clone, &path, text.as_bytes(), &key, &mut paths)?;
            }
            Verb::Roster(roster::RosterVerb::RotateKey) => {
                let new = rotated.as_ref().expect("made above");
                rotate(clone, head, author, &login, &key, new, now, &mut paths)?;
            }
            Verb::Roster(v) => {
                let mut roster = lead_check(head)?;
                edit_roster(&mut roster, v, &host, now)?;
                roster.version += 1;
                repo::write_signed(
                    clone,
                    roster::ROSTER_FILE,
                    &repo::json_bytes(&roster)?,
                    &key,
                    &mut paths,
                )?;
            }
            // CH4 (CHATS-IN-ONTOLOGY.md §7.3): the text was checked by `cards::build_card`, the
            // one builder of the view and the write; here only what a reader would refuse.
            Verb::TeamCard(card) => {
                if card.author != author {
                    return Err(TeamError::Invalid(
                        "a team card is signed by its author".into(),
                    ));
                }
                let plain = |s: &str| {
                    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                };
                if !plain(&card.id)
                    || card.title.trim().is_empty()
                    || card.title.chars().count() > cards::CARD_TITLE_MAX
                    || card.body.chars().count() > cards::CARD_BODY_MAX
                {
                    return Err(TeamError::Invalid("not a card a reader would take".into()));
                }
                let path = format!("{}/{}.json", cards::CARDS_DIR, card.id);
                if read(head, &path).is_some() {
                    return Err(TeamError::Invalid(format!("card {} exists", card.id)));
                }
                repo::write_signed(clone, &path, &repo::json_bytes(card)?, &key, &mut paths)?;
            }
            // CH8 (CHATS-IN-ONTOLOGY.md §8.3): the text was checked by `chat::build_piece`, the
            // one builder of the view and the write; here what a reader would refuse.
            Verb::ChatPiece(piece) => {
                if piece.author != author || piece.key != fp {
                    return Err(TeamError::Invalid(
                        "a piece is signed by its author with this machine's key".into(),
                    ));
                }
                chat::piece_ok(piece).map_err(|why| {
                    TeamError::Invalid(format!("not a piece a reader would take ({why})"))
                })?;
                let bytes = repo::json_bytes(piece)?;
                if bytes.len() > chat::PIECE_MAX_BYTES {
                    return Err(TeamError::Invalid(format!(
                        "a piece's file is at most {} bytes",
                        chat::PIECE_MAX_BYTES
                    )));
                }
                let path = chat::piece_path(&login, &piece.id, piece.built_at);
                if read(head, &path).is_some() {
                    return Err(TeamError::Invalid(format!("piece {} exists", piece.id)));
                }
                repo::write_signed(clone, &path, &bytes, &key, &mut paths)?;
            }
        }
        Ok(paths)
    })?;
    if let (Some(new), VerbOutcome::Pushed { .. }) = (&rotated, &outcome) {
        // The new key replaces this machine's only after the push: a queued rotation leaves
        // the old key in place.
        let path = team.publish_key();
        let old = path.with_extension("key.old");
        std::fs::rename(&path, &old).map_err(|source| TeamError::Io {
            path: path.clone(),
            source,
        })?;
        sign::save_key(&path, new)?;
        let _ = std::fs::remove_file(old);
    }
    Ok(outcome)
}

fn verb_name(verb: &Verb) -> &'static str {
    match verb {
        Verb::Ontology(_) => "ontology",
        Verb::Directive(_) => "directive",
        Verb::Card(_) => "card",
        Verb::Roster(roster::RosterVerb::RotateKey) => "rotate-key",
        Verb::Roster(_) => "roster",
        Verb::Withdraw { .. } => "withdraw",
        Verb::TeamCard(_) => "card new",
        Verb::ChatPiece(_) => "share",
    }
}

/// `now` as `2026-12-18T10:00:00Z`.
pub fn rfc3339(now: u64) -> String {
    chrono::DateTime::from_timestamp(i64::try_from(now).unwrap_or(0), 0)
        .unwrap_or_default()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// The UTC date of `at`, `YYYY-MM-DD`.
pub fn day_of(at: u64) -> String {
    chrono::DateTime::from_timestamp(i64::try_from(at).unwrap_or(0), 0)
        .unwrap_or_default()
        .format("%Y-%m-%d")
        .to_string()
}

/// One line appended to a signed JSON-lines file (the whole file re-signed).
fn append_line(
    clone: &Path,
    head: &str,
    path: &str,
    line: &str,
    key: &sign::PrivateKey,
    paths: &mut Vec<String>,
) -> Result<()> {
    let mut bytes = repo::show(clone, head, path).unwrap_or_default();
    if bytes.iter().filter(|b| **b == b'\n').count() >= cards::CARD_LINES_MAX {
        return Err(TeamError::Invalid(format!("{path} is full")));
    }
    if !bytes.is_empty() && !bytes.ends_with(b"\n") {
        bytes.push(b'\n');
    }
    bytes.extend_from_slice(line.as_bytes());
    bytes.push(b'\n');
    repo::write_signed(clone, path, &bytes, key, paths)
}

/// `ids` withdrawn by `login`, one signed line each; one the file names already is not repeated.
fn withdraw_lines(
    clone: &Path,
    head: &str,
    login: &str,
    ids: &[String],
    at: u64,
    key: &sign::PrivateKey,
    paths: &mut Vec<String>,
) -> Result<()> {
    let path = format!("people/{login}/{}", cards::WITHDRAWN_FILE);
    let have = repo::show(clone, head, &path).unwrap_or_default();
    let have: std::collections::HashSet<String> = String::from_utf8_lossy(&have)
        .lines()
        .filter_map(|l| serde_json::from_str::<Withdrawn>(l).ok())
        .map(|w| w.packet)
        .collect();
    let mut lines: Vec<String> = Vec::new();
    for id in ids.iter().filter(|id| !have.contains(*id)) {
        let line = Withdrawn {
            v: FILE_VERSION,
            packet: id.clone(),
            at,
        };
        lines.push(serde_json::to_string(&line).map_err(|e| TeamError::Invalid(e.to_string()))?);
    }
    match lines.is_empty() {
        true => Ok(()),
        false => append_line(clone, head, &path, &lines.join("\n"), key, paths),
    }
}

/// A roster edit of a lead (§3.5, §8.1, audit F4, F14).
fn edit_roster(roster: &mut Roster, verb: &roster::RosterVerb, host: &str, now: u64) -> Result<()> {
    use roster::RosterVerb;
    let bad = |why: String| Err(TeamError::Invalid(why));
    let login_of = |account: &str| account.rsplit('/').next().unwrap_or_default().to_owned();
    match verb {
        RosterVerb::Add { login, key } => {
            repo::account_parts(&format!("acct:{host}/{login}"))?;
            if !key.starts_with("SHA256:") {
                return bad("a key is named by its SHA256:… fingerprint".into());
            }
            // Vouched from the key's own start: the identity file states when it began, and a
            // member's first files (signed before the lead got to it) verify too.
            let entry = KeyEntry {
                fingerprint: key.clone(),
                public: None,
                since: 0,
                until: None,
            };
            match roster
                .members
                .iter_mut()
                .find(|m| login_of(&m.account) == *login)
            {
                Some(m) if m.keys.iter().any(|k| k.fingerprint == *key) => {}
                Some(m) => m.keys.push(entry),
                None => roster.members.push(Member {
                    account: format!("acct:{host}/{login}"),
                    status: MemberStatus::Active,
                    since: now,
                    keys: vec![entry],
                }),
            }
        }
        RosterVerb::AddLead { account, key } => {
            repo::account_parts(account)?;
            if key.public.is_none() {
                return bad("a lead's key is listed with its public half".into());
            }
            match roster.leads.iter_mut().find(|l| l.account == *account) {
                Some(l) if l.keys.iter().any(|k| k.fingerprint == key.fingerprint) => {}
                Some(l) => {
                    l.status = MemberStatus::Active;
                    l.keys.push(key.clone());
                }
                None => roster.leads.push(Member {
                    account: account.clone(),
                    status: MemberStatus::Active,
                    since: now,
                    keys: vec![key.clone()],
                }),
            }
        }
        RosterVerb::Remove { login } => {
            let active_leads = roster
                .leads
                .iter()
                .filter(|l| l.status == MemberStatus::Active)
                .count();
            let found = roster
                .members
                .iter_mut()
                .chain(roster.leads.iter_mut().filter(|_| active_leads > 1))
                .find(|m| login_of(&m.account) == *login && m.status == MemberStatus::Active);
            match found {
                Some(m) => {
                    m.status = MemberStatus::Left;
                    m.since = now;
                }
                None => return bad(format!("no active member {login} (the last lead stays)")),
            }
        }
        RosterVerb::RetireKey { fingerprint } => {
            let mut found = false;
            for k in (roster.leads.iter_mut().chain(roster.members.iter_mut()))
                .flat_map(|m| m.keys.iter_mut())
            {
                if k.fingerprint == *fingerprint && k.until.is_none() {
                    k.until = Some(now);
                    found = true;
                }
            }
            if !found {
                return bad(format!("no live key {fingerprint} in the roster"));
            }
        }
        RosterVerb::RotateKey => return bad("rotate-key edits the person's identity file".into()),
        RosterVerb::Scope { entry, add } => {
            let entry = entry.trim().trim_end_matches('/').to_owned();
            let parts = entry
                .strip_prefix("repo:")
                .unwrap_or(&entry)
                .split('/')
                .count();
            let list = match (entry.starts_with("repo:"), parts) {
                (true, 3) => &mut roster.scope.repositories,
                (false, 2) => &mut roster.scope.organizations,
                _ => {
                    return bad(format!(
                        "a scope entry is <host>/<owner> or repo:<host>/<owner>/<name>, not {}",
                        hae_protocol::text::visible(&entry)
                    ));
                }
            };
            let had = list.iter().any(|e| e.eq_ignore_ascii_case(&entry));
            match (add, had) {
                (true, false) => list.push(entry),
                (false, true) => list.retain(|e| !e.eq_ignore_ascii_case(&entry)),
                (true, true) => return bad(format!("{entry} is in the scope already")),
                (false, false) => return bad(format!("{entry} is not in the scope")),
            }
        }
    }
    Ok(())
}

/// `hae team rotate-key` (§3.5, audit F4): the new key appended with `since` = now, the old
/// one closed with `until` = now, the identity file signed once with the old key; a lead's
/// roster entry gets the same change, signed by the old (still listed) lead key.
#[allow(clippy::too_many_arguments)]
fn rotate(
    clone: &Path,
    head: &str,
    author: &str,
    login: &str,
    old: &sign::PrivateKey,
    new: &sign::PrivateKey,
    now: u64,
    paths: &mut Vec<String>,
) -> Result<()> {
    let old_fp = sign::fingerprint(old.public_key());
    let entry = KeyEntry {
        fingerprint: sign::fingerprint(new.public_key()),
        public: Some(
            new.public_key()
                .to_openssh()
                .map_err(|e| TeamError::Invalid(format!("key: {e}")))?,
        ),
        since: now,
        until: None,
    };
    let close = |keys: &mut Vec<KeyEntry>| {
        for k in keys
            .iter_mut()
            .filter(|k| k.fingerprint == old_fp && k.until.is_none())
        {
            k.until = Some(now);
        }
        keys.push(entry.clone());
    };
    let path = format!("people/{login}/{}", identity::IDENTITY_FILE);
    let mut id: Identity = repo::show(clone, head, &path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or_else(|| TeamError::Invalid("no identity file: run `hae team join`".into()))?;
    if !id.keys.iter().any(|k| k.fingerprint == old_fp) {
        return Err(TeamError::Invalid(
            "this machine's key is not in the identity file".into(),
        ));
    }
    close(&mut id.keys);
    repo::write_signed(clone, &path, &repo::json_bytes(&id)?, old, paths)?;
    if let Some(mut roster) = repo::show(clone, head, roster::ROSTER_FILE)
        .ok()
        .and_then(|b| serde_json::from_slice::<Roster>(&b).ok())
        && let Some(lead) = roster
            .leads
            .iter_mut()
            .find(|l| l.account == author && l.keys.iter().any(|k| k.fingerprint == old_fp))
    {
        close(&mut lead.keys);
        roster.version += 1;
        repo::write_signed(
            clone,
            roster::ROSTER_FILE,
            &repo::json_bytes(&roster)?,
            old,
            paths,
        )?;
    }
    Ok(())
}

/// A file withheld from every store (§3.5, §5.2): listed in `/team status`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Withheld {
    /// The login whose directory holds the file, or `team` for `team/`.
    pub login: String,
    /// Repository-relative path.
    pub file: String,
    /// `unverified`, `rolled back`, `over the daily cap`, `left`, `distrusted`, `suspicious`,
    /// `malformed`, `unknown key`, …
    pub reason: String,
}

/// What a sync did (§5.5).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncReport {
    /// The commit now applied, when the clone has one.
    pub head: Option<String>,
    /// Files applied in this sync.
    pub applied: u64,
    pub withheld: Vec<Withheld>,
    /// The fetch could not reach the remote: the clone's state was applied.
    pub offline: bool,
    /// Why the fetch failed when the person must fix it (certificate, sign-in, not found).
    pub offline_reason: Option<String>,
    /// Directives that became live for this person in this sync.
    pub new_directives: u64,
}

/// `git fetch` + `--ff-only` merge + the rebuild of the changed part of the team store (§5.5):
/// the files changed since the last applied commit (`git diff --name-only`), plus the files
/// withheld before (a later roster or anchor may verify them), read from the object store,
/// verified and applied in the fixed order. Offline applies the clone as it is; a rewritten
/// remote history is refused (T9) and nothing is applied.
pub fn sync(team: &TeamPaths, store: &dyn hae_knowledge::Store, now: u64) -> Result<SyncReport> {
    sync_within(
        team,
        store,
        now,
        std::time::Duration::from_secs(repo::SYNC_BUDGET_SECS),
    )
}

/// [`sync`] within `budget` (T10): the files left when it runs out are withheld as
/// [`build::DEFERRED`] and applied by the next sync.
pub fn sync_within(
    team: &TeamPaths,
    store: &dyn hae_knowledge::Store,
    now: u64,
    budget: std::time::Duration,
) -> Result<SyncReport> {
    let deadline = std::time::Instant::now() + budget;
    let clone = team.clone_dir();
    if !clone.join(".git").is_dir() {
        return Err(TeamError::NoTeam);
    }
    let _one = repo::clone_lock(team);
    let fetched = repo::run(Some(&clone), &repo::Git::Fetch, repo::FETCH_DEADLINE_SECS);
    let offline = fetched.is_err();
    let reason = fetched.err().as_ref().and_then(repo::fetch_reason);
    if !offline {
        repo::fast_forward(&clone, &repo::default_branch(&clone)?)?;
    }
    let mut state = state::State::load(team)?;
    let mut report = apply_head(
        team,
        store,
        &mut state,
        false,
        Some(offline),
        now,
        Some(deadline),
    )?;
    report.offline_reason = reason;
    Ok(report)
}

/// The lock a sync and a write hold while they change the clone and its state file.
pub fn lock_clone(team: &TeamPaths) -> repo::CloneLock {
    repo::clone_lock(team)
}

/// `join --lead-key`: the lead keys the person compared out of band, kept as anchors.
pub fn anchor_leads(team: &TeamPaths, keys: &[String]) -> Result<()> {
    let _one = repo::clone_lock(team);
    let mut state = state::State::load(team)?;
    for fp in keys {
        if !state.anchors.contains(fp) {
            state.anchors.push(fp.clone());
        }
    }
    state.save(team)
}

/// What this machine just wrote and pushed ([`run_verb`]), applied to its own store at once
/// (T78-001): no fetch, so the record of the last sync stays as it was.
pub fn apply_written(
    team: &TeamPaths,
    store: &dyn hae_knowledge::Store,
    now: u64,
) -> Result<SyncReport> {
    let deadline =
        std::time::Instant::now() + std::time::Duration::from_secs(repo::SYNC_BUDGET_SECS);
    let _one = repo::clone_lock(team);
    let mut state = state::State::load(team)?;
    apply_head(team, store, &mut state, false, None, now, Some(deadline))
}

/// Apply the clone's head to `store` (`full`: every file). `offline`: how the fetch before it
/// went; `None`: there was none.
fn apply_head(
    team: &TeamPaths,
    store: &dyn hae_knowledge::Store,
    state: &mut state::State,
    full: bool,
    offline: Option<bool>,
    now: u64,
    deadline: Option<std::time::Instant>,
) -> Result<SyncReport> {
    let clone = team.clone_dir();
    let Ok(head) = repo::rev_parse(&clone, "HEAD") else {
        // An empty repository: nothing to apply yet.
        return Ok(SyncReport {
            offline: offline.unwrap_or(state.offline),
            ..SyncReport::default()
        });
    };
    let mut reader = build::Reader::open(&clone, &head)?;
    reader.known = (state.last_applied.as_deref()).and_then(|l| reader.history.at_of(l));
    let changed = match &state.last_applied {
        _ if full => reader.files.clone(),
        Some(last) if *last == head => Default::default(),
        Some(last) => repo::diff_names(&clone, last, &head)
            .map(|v| v.into_iter().collect())
            .unwrap_or_else(|_| reader.files.clone()),
        None => reader.files.clone(),
    };
    let full = full || state.last_applied.is_none() || state.rows < build::ROWS;
    let mut report = build::apply(team, store, state, &reader, changed, full, now, deadline)?;
    report.offline = offline.unwrap_or(state.offline);
    // A state of before T107-013 has the version alone.
    if state.vocabulary_version.is_some() && state.vocabulary.is_none() {
        state.vocabulary = build::vocabulary(team, now).ok().flatten();
    }
    state.last_applied = Some(head);
    state.rows = build::ROWS;
    state.offline = report.offline;
    if offline == Some(false) {
        state.last_sync = Some(now);
    }
    state.save(team)?;
    Ok(report)
}

/// The whole team store rebuilt from the clone (`hae team rebuild`): no fetch; every row
/// dropped and every file applied again. The roster's version chain, the anchors and the
/// person's choices are kept (they are not in the clone), and so is what the forge said of the
/// scope's repositories, with this machine's own links to their cards (T96-006): no fetch brings
/// those back, and a board without them is wrong until the next sync.
pub fn rebuild(team: &TeamPaths, store: &dyn hae_knowledge::Store, now: u64) -> Result<SyncReport> {
    if !team.clone_dir().join(".git").is_dir() {
        return Err(TeamError::NoTeam);
    }
    let _one = repo::clone_lock(team);
    let mut state = state::State::load(team)?;
    let kept = kanban::mirrored(store, state.roster.as_ref().map(|r| &r.scope))?;
    let directives = kanban::nodes_of(store, &[hae_knowledge::NodeKind::Directive])?;
    state.known_directives = directives.into_iter().map(|n| n.key).collect();
    store.clear(true)?;
    store.apply(kept, now)?;
    state.last_applied = None;
    state.withheld.clear();
    state.packets_per_day.clear();
    state.withdrawn.clear();
    state.records.clear();
    state.vocabulary_version = None;
    state.vocabulary = None;
    apply_head(team, store, &mut state, true, Some(false), now, None)
}

/// Sign and commit `packet` under the author's directory and push (§5.2): `Queued` leaves it in
/// the outbox. The packet is written to the outbox first, and every packet waiting there goes
/// with it, so nothing a person approved is lost to a failed push.
pub fn publish(team: &TeamPaths, packet: &Packet, now: u64) -> Result<VerbOutcome> {
    let key = sign::load_key(&team.publish_key())?
        .ok_or_else(|| TeamError::Invalid("no publishing key: run `hae team join` first".into()))?;
    if sign::fingerprint(key.public_key()) != packet.key {
        return Err(TeamError::Invalid(
            "the packet names another key than this machine's".into(),
        ));
    }
    repo::account_parts(&packet.author)?;
    let bytes = repo::json_bytes(packet)?;
    if bytes.len() > packet::PACKET_MAX_BYTES {
        return Err(TeamError::Invalid(format!(
            "the packet is above {} bytes",
            packet::PACKET_MAX_BYTES
        )));
    }
    let outbox = team.outbox();
    let io = |path: &Path| {
        let path = path.to_owned();
        move |source| TeamError::Io { path, source }
    };
    std::fs::create_dir_all(&outbox).map_err(io(&outbox))?;
    let file = outbox.join(format!("{}.json", packet.id));
    std::fs::write(&file, &bytes).map_err(io(&file))?;
    flush_outbox(team, &key, now)
}

/// Push every packet of the outbox in one commit, the earlier records of the same chats withdrawn
/// in it (T106-001); on success they leave the outbox.
pub fn flush_outbox(team: &TeamPaths, key: &sign::PrivateKey, _now: u64) -> Result<VerbOutcome> {
    let outbox = team.outbox();
    let mut waiting: Vec<(PathBuf, Packet)> = Vec::new();
    for entry in std::fs::read_dir(&outbox).map_err(|source| TeamError::Io {
        path: outbox.clone(),
        source,
    })? {
        let path = entry
            .map_err(|source| TeamError::Io {
                path: outbox.clone(),
                source,
            })?
            .path();
        if path.extension().is_some_and(|e| e == "json")
            && let Ok(bytes) = std::fs::read(&path)
            && let Ok(p) = serde_json::from_slice::<Packet>(&bytes)
        {
            waiting.push((path, p));
        }
    }
    waiting.sort_by(|a, b| a.1.id.cmp(&b.1.id));
    // A chat published twice before it could be sent: only the later one is sent.
    let chat = |p: &Packet| (p.author.clone(), p.session.reference.clone());
    let last: BTreeMap<_, _> = (waiting.iter())
        .map(|(_, p)| (chat(p), p.id.clone()))
        .collect();
    waiting.retain(|(file, p)| {
        let stands = last.get(&chat(p)) == Some(&p.id);
        if !stands {
            let _ = std::fs::remove_file(file);
        }
        stands
    });
    let message = format!("hae team: publish {} packet(s)", waiting.len());
    let outcome = repo::write_with_retry(team, &message, |clone, head| {
        let mut paths = Vec::new();
        let mut replaced: BTreeMap<String, (u64, Vec<String>)> = BTreeMap::new();
        for (file, p) in &waiting {
            // Dropped by the person, or pushed by another process, since it was read.
            if !file.is_file() {
                continue;
            }
            let (_, login) = repo::account_parts(&p.author)?;
            let path = packet::packet_path(&login, p.built_at, &p.id);
            if repo::show(clone, head, &path).is_ok() {
                continue;
            }
            repo::write_signed(clone, &path, &repo::json_bytes(p)?, key, &mut paths)?;
            let older = build::same_chat(clone, head, &login, &p.session.reference)?;
            let of = replaced.entry(login).or_default();
            // the hour the record says too, not the second (audit F7)
            of.0 = of.0.max(p.built_at);
            of.1.extend(older);
        }
        for (login, (at, ids)) in replaced {
            // A full file stops no publish: a reader folds the chat's records by itself.
            let _ = withdraw_lines(clone, head, &login, &ids, at, key, &mut paths);
        }
        Ok(paths)
    })?;
    if let VerbOutcome::Pushed { .. } = outcome {
        for (path, _) in &waiting {
            let _ = std::fs::remove_file(path);
        }
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn team_hash_and_paths() {
        let a = TeamPaths::new(Path::new("/data"), "git@github.com:acme/team-knowledge.git");
        let b = TeamPaths::new(Path::new("/data"), "https://github.com/acme/team-knowledge");
        assert_eq!(a.hash, b.hash);
        assert_eq!(a.hash.len(), 16);
        assert!(a.hash.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(a.dir, Path::new("/data/team").join(&a.hash));
        assert_eq!(a.key(), format!("team:{}", a.hash));
        assert_eq!(a.clone_dir(), a.dir.join("repo"));
        assert!(is_team_path(Path::new("/data"), &a.publish_key()));
        assert!(!is_team_path(
            Path::new("/data"),
            Path::new("/data/team/../knowledge/x")
        ));
        assert!(!is_team_path(Path::new("/data"), Path::new("/data/teamX")));
    }
}
