//! The team store builder (docs/design/KNOWLEDGE-CORE-2.md §5.5; audit F4, F8, F11, F12, F13;
//! TK2): every file of the clone's head read from the object store, verified against a vouched
//! key valid at the file's own time, and applied to the team store in the fixed order (identity
//! files, roster, vocabulary, directives, packets by id, withdrawals, card lines, team cards). A
//! file that does not verify is withheld: no row in any store, a line in `/team status`.

use crate::history::{At, History};
use crate::identity::{IDENTITY_FILE, Identity, KeyEntry};
use crate::packet::Packet;
use crate::repo;
use crate::roster::{MemberStatus, ROSTER_FILE, Roster};
use crate::sign;
use crate::state::{ChatRecords, State};
use crate::vocabulary::{ConceptStatus, PROPOSALS_DIR, VOCABULARY_FILE, Vocabulary};
use crate::{CardLineKind, SyncReport, TeamPaths, Withheld};
use hae_knowledge::{
    Batch, Evidence, NewEdge, NewNode, Node, NodeKind, Origin, Relation, Store, Trust,
};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

const SOURCE: &str = "team";

/// What a repository path is (anything else, or a path in the wrong directory, is ignored).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    // In apply order.
    Identity { login: String },
    Roster,
    Vocabulary,
    Proposal,
    Directive { id: String },
    // `id` first: packets apply in id order (UUID v7, time-ordered) across authors.
    Packet { id: String, login: String },
    // CH8: a piece of a chat (CHATS-IN-ONTOLOGY.md §8.3), after the records, before withdrawals.
    ChatPiece { id: String, login: String },
    Withdrawn { login: String },
    Cards { login: String },
    TeamCard { id: String },
}

fn safe_name(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('.')
        && s.len() <= 100
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

pub(crate) fn classify(path: &str) -> Option<Kind> {
    let parts: Vec<&str> = path.split('/').collect();
    let stem = |name: &str, ext: &str| {
        name.strip_suffix(ext)
            .filter(|s| safe_name(s))
            .map(str::to_owned)
    };
    match parts.as_slice() {
        ["team", "roster.json"] => Some(Kind::Roster),
        ["team", "ontology", "vocabulary.json"] => Some(Kind::Vocabulary),
        ["team", "ontology", "proposals", f] => stem(f, ".json").map(|_| Kind::Proposal),
        ["team", "directives", f] => stem(f, ".md").map(|id| Kind::Directive { id }),
        ["people", login, f] if safe_name(login) => match *f {
            IDENTITY_FILE => Some(Kind::Identity {
                login: (*login).into(),
            }),
            crate::cards::WITHDRAWN_FILE => Some(Kind::Withdrawn {
                login: (*login).into(),
            }),
            f if f.starts_with("cards.") && f.ends_with(".jsonl") => Some(Kind::Cards {
                login: (*login).into(),
            }),
            _ => None,
        },
        ["people", login, "packets", yyyy, mm, f]
            if safe_name(login)
                && yyyy.len() == 4
                && mm.len() == 2
                && (yyyy.chars().chain(mm.chars())).all(|c| c.is_ascii_digit()) =>
        {
            stem(f, ".json").map(|id| Kind::Packet {
                login: (*login).into(),
                id,
            })
        }
        ["people", login, crate::chat::CHAT_DIR, yyyy, mm, f]
            if safe_name(login)
                && yyyy.len() == 4
                && mm.len() == 2
                && (yyyy.chars().chain(mm.chars())).all(|c| c.is_ascii_digit()) =>
        {
            stem(f, ".json").map(|id| Kind::ChatPiece {
                login: (*login).into(),
                id,
            })
        }
        ["cards", f] => stem(f, ".json").map(|id| Kind::TeamCard { id }),
        _ => None,
    }
}

/// The clone at one commit, read from the object store only, with its history (T48A).
pub(crate) struct Reader<'a> {
    pub clone: &'a Path,
    pub head: String,
    /// Every path the history ever held (T48-009: a removal is not a signed act, so it changes
    /// nothing; a record ends only by a signed withdrawal of someone allowed).
    pub files: BTreeSet<String>,
    /// The head's files only (the proposals a lead triages).
    pub at_head: BTreeSet<String>,
    pub history: History,
    /// `<rev>:<path>` → (blob id, bytes), read ahead in one `git cat-file --batch`.
    cache: RefCell<HashMap<String, (String, Vec<u8>)>>,
    /// Packet id → the files carrying it ([`Reader::packet_owner`]).
    owners: RefCell<Option<HashMap<String, Vec<String>>>>,
    /// The head this reader applied before (T48-014: a record it held outranks one it did not).
    pub known: Option<At>,
}

/// One signed version of a file (T48-013, T48-014): its bytes, the key that signed them, and
/// every commit that introduced its signature's bytes (any path; oldest first). The record is
/// the signature: a re-commit, a removal and re-add, a rename or a merge of the same bytes adds
/// commits to `at` and never moves its first.
pub(crate) struct Version {
    pub bytes: Vec<u8>,
    pub fp: String,
    pub at: Vec<At>,
}

/// [`Reader::rank`].
pub(crate) type Rank = (bool, At);

impl Version {
    /// The record's place among claims: its first commit (git's topological order).
    fn first(&self) -> At {
        self.at.first().copied().unwrap_or_default()
    }
}

/// Every signed version a path ever had, oldest record first, and why its last state (the
/// newest commit that changed it or its signature) is not one (an unsigned change).
pub(crate) struct Versions {
    pub signed: Vec<Version>,
    pub current: Option<&'static str>,
}

impl Reader<'_> {
    pub(crate) fn open<'a>(clone: &'a Path, head: &str) -> crate::Result<Reader<'a>> {
        let at_head: BTreeSet<String> = repo::ls_tree_blobs(clone, head)?.into_keys().collect();
        let history = History::load(clone, head)?;
        Ok(Reader {
            clone,
            head: head.to_owned(),
            files: (history.paths().cloned())
                .chain(at_head.iter().cloned())
                .collect(),
            at_head,
            history,
            cache: Default::default(),
            owners: Default::default(),
            known: None,
        })
    }

    /// The commits whose `path` and signature hold each version (every commit that changed
    /// either), oldest first.
    fn version_commits(&self, path: &str) -> Vec<At> {
        let mut commits = self.history.versions(path);
        commits.extend(
            self.history
                .versions(&format!("{path}{}", sign::SIG_SUFFIX)),
        );
        commits.sort_unstable();
        commits.dedup();
        commits
    }

    fn version_names(&self, path: &str) -> impl Iterator<Item = String> + '_ {
        let sig = format!("{path}{}", sign::SIG_SUFFIX);
        let path = path.to_owned();
        (self.version_commits(&path).into_iter()).flat_map(move |at| {
            let sha = self.history.sha(at);
            [format!("{sha}:{path}"), format!("{sha}:{sig}")]
        })
    }

    /// Reads every version of `paths` and their signatures in one process (a sync of many
    /// packets; the roster and identity walks).
    pub(crate) fn prefetch<'p>(&self, paths: impl Iterator<Item = &'p String>) {
        let names: Vec<String> = {
            let cache = self.cache.borrow();
            (paths.flat_map(|p| self.version_names(p).collect::<Vec<_>>()))
                .filter(|n| !cache.contains_key(n))
                .collect()
        };
        if let Ok(found) = repo::cat_many_ids(self.clone, &names) {
            self.cache.borrow_mut().extend(found);
        }
    }

    fn read_name(&self, name: &str) -> Option<(String, Vec<u8>)> {
        if let Some(found) = self.cache.borrow_mut().remove(name) {
            return Some(found);
        }
        repo::cat_many_ids(self.clone, &[name.to_owned()])
            .ok()?
            .remove(name)
    }

    /// Every signed version of `path` (T48-013, T48-014). A version is a pair of bytes and
    /// signature some commit held together; one whose signature verifies is a record, dated by
    /// the commits that introduced its signature. The record set never loses a version: an
    /// unsigned overwrite or truncation only adds a pair that does not verify.
    pub(crate) fn versions(&self, path: &str) -> Versions {
        let sig = format!("{path}{}", sign::SIG_SUFFIX);
        let commits = self.version_commits(path);
        // Each pair once; a verified one's first commit.
        let mut seen: BTreeMap<(String, String), Option<At>> = BTreeMap::new();
        let mut out = Versions {
            signed: Vec::new(),
            current: None,
        };
        let mut current = None;
        for commit in commits {
            let sha = self.history.sha(commit);
            let Some((blob, bytes)) = self.read_name(&format!("{sha}:{path}")) else {
                continue;
            };
            let Some((sig_blob, sig)) = self.read_name(&format!("{sha}:{sig}")) else {
                (out.current, current) = (Some("unsigned"), None);
                continue;
            };
            let pair = (blob, sig_blob.clone());
            let first = match seen.get(&pair) {
                Some(first) => *first,
                None => {
                    let first = verified(bytes, sig).ok().map(|(bytes, fp)| {
                        let mut at = self.history.intros(&sig_blob).to_vec();
                        if at.is_empty() {
                            at.push(commit);
                        }
                        let v = Version { bytes, fp, at };
                        let first = v.first();
                        out.signed.push(v);
                        first
                    });
                    seen.insert(pair, first);
                    first
                }
            };
            (out.current, current) = (first.is_none().then_some("unverified"), first);
        }
        // The last state replays an older record than the newest one: changes nothing.
        if current.is_some_and(|c| out.signed.iter().any(|v| v.first() > c)) {
            out.current = Some("rolled back");
        }
        out.signed.sort_by_key(Version::first);
        out
    }

    /// A record's rank among claims (T48-014), lowest first: one the head this reader applied
    /// before held outranks one it did not (a later commit, a merge of a branch forked earlier
    /// included, never moves a claim it decided), then its first commit.
    pub(crate) fn rank(&self, v: &Version) -> Rank {
        let new = !self.known.is_some_and(|k| self.history.held(&v.at, &[k]));
        (new, v.first())
    }

    /// The file that owns packet `id` (T48-001, T48-014): of the packet files carrying that id
    /// (any person may name a file after any id), `decided` when it still stands, else the one
    /// whose standing record ranks first; `rank` gives a file's (`None`: none stands). Also
    /// whether the id is contested.
    pub(crate) fn packet_owner(
        &self,
        id: &str,
        decided: Option<&String>,
        rank: impl Fn(&str) -> Option<Rank>,
    ) -> (Option<String>, bool) {
        let mut owners = self.owners.borrow_mut();
        let owners = owners.get_or_insert_with(|| {
            let mut out: HashMap<String, Vec<String>> = HashMap::new();
            for path in &self.files {
                // `[A16]` A piece's id is owned and withdrawn as a record's is.
                if let Some(Kind::Packet { id, .. } | Kind::ChatPiece { id, .. }) = classify(path) {
                    out.entry(id).or_default().push(path.clone());
                }
            }
            out
        });
        let Some(files) = owners.get(id) else {
            return (None, false);
        };
        if let [only] = files.as_slice() {
            return (Some(only.clone()), false);
        }
        if let Some(d) = decided.filter(|d| files.contains(d) && rank(d).is_some()) {
            return (Some(d.clone()), true);
        }
        let owner = (files.iter())
            .filter_map(|f| Some((rank(f)?, f)))
            .min()
            .map(|(_, f)| f.clone());
        (owner, true)
    }
}

/// The newest signed version of `path` that `check` accepts (T48-013): a newer version refused
/// (unsigned, a key not valid, another person's) leaves the one before standing. Also why the
/// file's last state is not what stands, for `/team status`.
fn standing<T>(
    reader: &Reader,
    path: &str,
    mut check: impl FnMut(&Version) -> Result<T, String>,
) -> (Option<(T, Version)>, Option<String>) {
    let versions = reader.versions(path);
    let mut why = versions.current.map(str::to_owned);
    let newest = versions.signed.len();
    for (i, v) in versions.signed.into_iter().enumerate().rev() {
        match check(&v) {
            Ok(t) => return (Some((t, v)), why),
            Err(e) if i + 1 == newest => _ = why.get_or_insert(e),
            Err(_) => {}
        }
    }
    (None, why)
}

fn verified(bytes: Vec<u8>, sig: Vec<u8>) -> Result<(Vec<u8>, String), &'static str> {
    let sig = String::from_utf8(sig).map_err(|_| "unverified")?;
    let key = sign::signer(&sig).map_err(|_| "unverified")?;
    sign::verify(&key, &bytes, &sig).map_err(|_| "unverified")?;
    Ok((bytes, sign::fingerprint(&key)))
}

/// Per key or name, the commits where a window closed.
type Ends = BTreeMap<String, Vec<At>>;

/// The reason a key is refused for a file introduced after its window closed.
const NOT_VALID: &str = "key not valid at the file's time";

/// Who may sign what at this head (§3.5, T48A): the accepted roster, the verified identity
/// files, and where each window ended in the repository's history.
pub(crate) struct Trusted<'r> {
    pub roster: Option<Roster>,
    pub identities: BTreeMap<String, Identity>,
    forge: BTreeMap<String, Vec<String>>,
    /// `<login> <fingerprint>` → where this reader noticed the forge stopped listing it.
    forge_ends: Ends,
    distrusted: Vec<String>,
    history: &'r History,
    /// A roster key's `until`: the accepted version that first stated it.
    roster_ends: Ends,
    /// `member <login>` / `lead <login>` → the accepted version that first marked it `left`.
    left: Ends,
    /// Per login, an identity key's `until`: the verified version that first stated it.
    identity_ends: BTreeMap<String, Ends>,
}

fn login_of(account: &str) -> Option<&str> {
    account
        .strip_prefix("acct:")?
        .split_once('/')
        .map(|(_, l)| l)
}

/// `person:<host>/<login>` of `acct:<host>/<login>`.
pub fn person_key(account: &str) -> String {
    format!(
        "person:{}",
        account.strip_prefix("acct:").unwrap_or(account)
    )
}

impl Trusted<'_> {
    /// Every roster entry (lead or member) of `login`.
    fn roster_keys(&self, login: &str) -> Vec<KeyEntry> {
        let Some(r) = &self.roster else {
            return Vec::new();
        };
        (r.leads.iter().chain(&r.members))
            .filter(|m| login_of(&m.account) == Some(login))
            .flat_map(|m| m.keys.iter().cloned())
            .collect()
    }

    /// A window that ended at `end` does not hold a record that exists from `at`.
    fn ended(&self, end: Option<&Vec<At>>, at: &[At]) -> bool {
        end.is_some_and(|end| !self.history.held(at, end))
    }

    /// The one vouching rule (§3.5, T48-003, T48-004): `login`'s key `fp` signs a file
    /// introduced at `at` when no window closed on it before (the person's identity `until`
    /// always; the roster's when the roster lists the key, which then decides; else the forge's
    /// removal), and it is vouched: by the roster, by the forge (listing it now, or until it
    /// stopped), or by `own`, the keys of the person's last verified identity file (rotation, a
    /// second machine), whose own windows are `own_ends`.
    fn key_ok(
        &self,
        login: &str,
        fp: &str,
        at: &[At],
        own: &[KeyEntry],
        own_ends: Option<&Ends>,
    ) -> Result<(), String> {
        if self.ended(own_ends.and_then(|e| e.get(fp)), at) {
            return Err(NOT_VALID.into());
        }
        if self.roster_keys(login).iter().any(|k| k.fingerprint == fp) {
            if self.ended(self.roster_ends.get(fp), at) {
                return Err(NOT_VALID.into());
            }
            return Ok(());
        }
        let forge_end = self.forge_ends.get(&format!("{login} {fp}"));
        if self.ended(forge_end, at) {
            return Err(NOT_VALID.into());
        }
        let forge = (self.forge.get(login)).is_some_and(|keys| keys.iter().any(|k| k == fp));
        if forge || forge_end.is_some() || own.iter().any(|k| k.fingerprint == fp) {
            Ok(())
        } else {
            Err("unknown key".into())
        }
    }

    /// `login`'s key `fp` may sign a file introduced at `at`: not distrusted, not a member who
    /// left before `at`, and [`Trusted::key_ok`] with the verified identity file.
    pub(crate) fn member_key(&self, login: &str, fp: &str, at: &[At]) -> Result<(), String> {
        let identity = self.identities.get(login);
        let account = identity.map(|i| i.primary.clone());
        if (self.distrusted.iter())
            .any(|d| Some(d) == account.as_ref() || login_of(d) == Some(login))
        {
            return Err("distrusted".into());
        }
        if self.ended(self.left.get(&format!("member {login}")), at) {
            return Err("left".into());
        }
        let own = identity.map(|i| i.keys.as_slice()).unwrap_or_default();
        self.key_ok(login, fp, at, own, self.identity_ends.get(login))
    }

    /// `fp` is a lead's key, live at `at` in the accepted roster: that lead's account.
    pub(crate) fn lead_key(&self, fp: &str, at: &[At]) -> Result<String, String> {
        let roster = self.roster.as_ref().ok_or("no verified roster")?;
        let lead = (roster.leads.iter())
            .find(|l| l.keys.iter().any(|k| k.fingerprint == fp))
            .ok_or("not a lead's key")?;
        if self.distrusted.contains(&lead.account) {
            return Err("distrusted".into());
        }
        let login = login_of(&lead.account).unwrap_or_default();
        if self.ended(self.roster_ends.get(fp), at)
            || self.ended(self.left.get(&format!("lead {login}")), at)
        {
            return Err(NOT_VALID.into());
        }
        Ok(lead.account.clone())
    }

    /// `login` is a lead of the accepted roster who had not left at `at` (§8.1: a lead confirms
    /// any link and withdraws any record).
    pub(crate) fn is_lead(&self, login: &str, at: &[At]) -> bool {
        self.roster
            .as_ref()
            .is_some_and(|r| r.leads.iter().any(|l| login_of(&l.account) == Some(login)))
            && !self.ended(self.left.get(&format!("lead {login}")), at)
    }
}

fn withheld(path: &str, reason: impl Into<String>) -> Withheld {
    let login = match path.split('/').collect::<Vec<_>>().as_slice() {
        ["people", login, ..] => (*login).to_owned(),
        _ => "team".to_owned(),
    };
    Withheld {
        login,
        file: path.to_owned(),
        reason: reason.into(),
    }
}

/// `fp` is a key of an active lead in `r` that no `until` closed: the key that may sign the next
/// roster.
fn live_lead<'r>(r: &'r Roster, fp: &str) -> Option<&'r crate::Member> {
    (r.leads.iter()).find(|l| {
        l.status == MemberStatus::Active
            && (l.keys.iter()).any(|k| k.fingerprint == fp && k.until.is_none())
    })
}

/// What the roster walk found: the accepted roster, why the newest version was refused, and
/// where each of its windows began.
struct RosterWalk {
    roster: Option<Roster>,
    refused: Option<Withheld>,
    ends: Ends,
    left: Ends,
}

/// The roster accepted by the version chain (§5.2, audit F4, T48-002), walked over every signed
/// version in the repository's history, oldest record first (T48-013, T48-014: an unsigned
/// overwrite adds no version, a re-commit moves none): a version is accepted when it is above the last
/// accepted one and signed by a live lead key of that one. The first is anchored by something
/// the roster does not choose: a lead whose key the forge lists for that login **and** whom the
/// forge names admin or maintainer of the team repository (`state.forge_leads`), a fingerprint
/// the person compared (`state.anchors`), or the roster this reader accepted before. Each
/// accepted version dates the windows it opens (a key's `until`, a member's `left`) at its
/// commit: a file introduced after that commit is outside the window, whatever it states.
fn accept_roster(reader: &Reader, state: &State) -> RosterWalk {
    let mut walk = RosterWalk {
        roster: None,
        refused: None,
        ends: BTreeMap::new(),
        left: BTreeMap::new(),
    };
    let mut accepted_at: Option<Vec<At>> = None;
    let mut last: Option<String> = None;
    let mut versions = reader.versions(ROSTER_FILE);
    // In the order the leads signed (the roster's own version), not where commits put them.
    let parsed = |v: &Version| serde_json::from_slice::<Roster>(&v.bytes).ok();
    versions
        .signed
        .sort_by_cached_key(|v| (parsed(v).map(|r| r.version), reader.rank(v)));
    for Version { bytes, fp, at } in versions.signed {
        let step = (|| -> Result<Option<Roster>, String> {
            let roster = serde_json::from_slice::<Roster>(&bytes).map_err(|_| "malformed")?;
            match &walk.roster {
                Some(prev) if roster.version < prev.version => Err("rolled back".into()),
                Some(prev) if roster.version == prev.version => match roster == *prev {
                    true => Ok(None),
                    false => Err("rolled back".into()),
                },
                Some(prev) => match live_lead(prev, &fp) {
                    Some(_) => Ok(Some(roster)),
                    None => Err("unverified".into()),
                },
                None => {
                    let lead = live_lead(&roster, &fp).ok_or("unverified")?;
                    let login = login_of(&lead.account).unwrap_or_default();
                    let forge = state.forge_leads.iter().any(|l| l == login)
                        && (state.forge_keys.get(login)).is_some_and(|keys| keys.contains(&fp));
                    if forge
                        || state.anchors.contains(&fp)
                        || state.roster.as_ref() == Some(&roster)
                    {
                        Ok(Some(roster))
                    } else {
                        Err(format!(
                            "unanchored: compare the lead key {fp} with the one `hae team init` printed, then accept it"
                        ))
                    }
                }
            }
        })();
        last = step.as_ref().err().cloned();
        if let Ok(Some(roster)) = step {
            for m in roster.leads.iter().chain(&roster.members) {
                for k in m.keys.iter().filter(|k| k.until.is_some()) {
                    (walk.ends.entry(k.fingerprint.clone())).or_insert_with(|| at.clone());
                }
            }
            for (role, list) in [("lead", &roster.leads), ("member", &roster.members)] {
                for m in list {
                    let name = format!("{role} {}", login_of(&m.account).unwrap_or_default());
                    match m.status {
                        MemberStatus::Left => {
                            _ = walk.left.entry(name).or_insert_with(|| at.clone())
                        }
                        MemberStatus::Active => _ = walk.left.remove(&name),
                    }
                }
            }
            walk.roster = Some(roster);
            accepted_at = Some(at);
        }
    }
    // The roster this reader accepted before is never given up for an older one.
    if let Some(kept) = &state.roster
        && walk
            .roster
            .as_ref()
            .is_none_or(|r| r.version < kept.version)
    {
        walk.roster = Some(kept.clone());
        let at = accepted_at.unwrap_or_else(|| vec![0]);
        for k in (kept.leads.iter().chain(&kept.members)).flat_map(|m| &m.keys) {
            if k.until.is_some() {
                (walk.ends.entry(k.fingerprint.clone())).or_insert_with(|| at.clone());
            }
        }
        last.get_or_insert_with(|| "rolled back".into());
    }
    let why = versions.current.map(str::to_owned).or(last);
    walk.refused = why.map(|why| withheld(ROSTER_FILE, why));
    walk
}

/// Who may sign what at this head (T48A): the roster walk, then every identity file walked over
/// its versions; plus the forge's signing keys and the person's distrusts from `state`.
fn trust<'r>(reader: &'r Reader, state: &State, out: &mut Vec<Withheld>) -> Trusted<'r> {
    let roster = ROSTER_FILE.to_owned();
    reader.prefetch(
        (reader.files.iter())
            .filter(|p| matches!(classify(p), Some(Kind::Identity { .. })))
            .chain([&roster]),
    );
    let walk = accept_roster(reader, state);
    out.extend(walk.refused);
    let history = &reader.history;
    let mut trusted = Trusted {
        roster: walk.roster,
        identities: BTreeMap::new(),
        forge: state.forge_keys.clone(),
        forge_ends: (state.forge_ends.iter())
            .map(|(k, sha)| (k.clone(), vec![history.at_of(sha).unwrap_or_default()]))
            .collect(),
        distrusted: state.distrusted.clone(),
        history,
        roster_ends: walk.ends,
        left: walk.left,
        identity_ends: BTreeMap::new(),
    };
    verify_identities(reader, &mut trusted, out);
    trusted
}

/// Every identity file, verified (§3.5, T48-003): its signed versions are walked oldest record
/// first (T48-013, T48-014) and a version stands when its login is its folder and its signer is one of its keys, vouched for
/// the login at that version's commit by [`Trusted::key_ok`] with the previous verified
/// version's keys and windows (a key once given an `until` keeps it). A version that does not
/// verify leaves the previous one standing (a second machine's key not vouched yet); two files
/// claiming one account or one key are both withheld.
fn verify_identities(reader: &Reader, trusted: &mut Trusted, out: &mut Vec<Withheld>) {
    let mut found: Vec<(String, String, Identity, Ends)> = Vec::new();
    for path in &reader.files {
        let Some(Kind::Identity { login }) = classify(path) else {
            continue;
        };
        let mut current: Option<Identity> = None;
        let mut ends: Ends = BTreeMap::new();
        let mut last = None;
        let versions = reader.versions(path);
        for Version { bytes, fp, at } in versions.signed {
            let step = (|| -> Result<Identity, String> {
                let identity = match serde_json::from_slice::<Identity>(&bytes) {
                    Ok(i)
                        if i.login == login
                            && login_of(&i.primary) == Some(login.as_str())
                            && i.keys.len() <= crate::identity::KEYS_MAX
                            && i.accounts.len() <= crate::identity::ACCOUNTS_MAX
                            && i.display.chars().count() <= crate::identity::DISPLAY_MAX =>
                    {
                        i
                    }
                    _ => return Err("malformed".into()),
                };
                if !identity.keys.iter().any(|k| k.fingerprint == fp) {
                    return Err("signed by a key the file does not list".into());
                }
                let own = current
                    .as_ref()
                    .map(|i| i.keys.as_slice())
                    .unwrap_or_default();
                trusted.key_ok(&login, &fp, &at, own, Some(&ends))?;
                Ok(identity)
            })();
            match step {
                Ok(identity) => {
                    for k in identity.keys.iter().filter(|k| k.until.is_some()) {
                        (ends.entry(k.fingerprint.clone())).or_insert_with(|| at.clone());
                    }
                    current = Some(identity);
                    last = None;
                }
                Err(why) => last = Some(why),
            }
        }
        if let Some(why) = versions.current.map(str::to_owned).or(last) {
            out.push(withheld(path, why));
        }
        if let Some(identity) = current {
            found.push((path.clone(), login, identity, ends));
        }
    }
    // One account, one key: one identity file (no silent merge).
    let mut claims: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, (_, _, id, _)) in found.iter().enumerate() {
        let names = std::iter::once(&id.primary)
            .chain(&id.accounts)
            .cloned()
            .chain(id.keys.iter().map(|k| k.fingerprint.clone()));
        for name in names.collect::<BTreeSet<_>>() {
            claims.entry(name).or_default().push(i);
        }
    }
    let twice: BTreeSet<usize> = claims
        .values()
        .filter(|v| v.len() > 1)
        .flatten()
        .copied()
        .collect();
    for (i, (path, login, identity, ends)) in found.into_iter().enumerate() {
        if twice.contains(&i) {
            out.push(withheld(&path, "claimed twice"));
        } else {
            trusted.identities.insert(login.clone(), identity);
            trusted.identity_ends.insert(login, ends);
        }
    }
}

fn node(key: &str, kind: NodeKind, label: &str, at: u64) -> NewNode {
    NewNode {
        key: key.to_owned(),
        kind,
        label: label.to_owned(),
        text: String::new(),
        origin: Origin::Det,
        source: SOURCE.into(),
        confidence: 1.0,
        evidence: Evidence::default(),
        valid_from: at,
        extra: json!({}),
        trust: Trust::Structural,
        author: None,
        packet: None,
    }
}

fn edge(src: &str, dst: &str, relation: Relation, at: u64) -> NewEdge {
    NewEdge {
        src_key: src.to_owned(),
        dst_key: dst.to_owned(),
        relation,
        origin: Origin::Det,
        source: SOURCE.into(),
        confidence: 1.0,
        evidence: Evidence::default(),
        valid_from: at,
        trust: Trust::Structural,
        author: None,
        packet: None,
        extra: json!({}),
    }
}

/// A shared node (a repository, a card) only when the store has none: another writer (the
/// forge mirror) owns its label.
fn placeholder(
    store: &dyn Store,
    batch: &mut Batch,
    key: &str,
    kind: NodeKind,
    label: &str,
    at: u64,
) {
    let present = matches!(store.node(key), Ok(Some(n)) if n.expired_at.is_none());
    if !present && !batch.nodes.iter().any(|n| n.key == key) {
        batch.nodes.push(node(key, kind, label, at));
    }
}

fn repo_label(repo_key: &str) -> String {
    let id = repo_key.strip_prefix("repo:").unwrap_or(repo_key);
    let mut parts = id.rsplitn(3, '/');
    match (parts.next(), parts.next()) {
        (Some(name), Some(owner)) => format!("{owner}/{name}"),
        _ => id.to_owned(),
    }
}

fn host_of(account: &str) -> &str {
    account
        .strip_prefix("acct:")
        .and_then(|a| a.split_once('/'))
        .map_or("", |(h, _)| h)
}

/// Unix seconds of a `YYYY-MM-DD` (UTC midnight).
fn date_secs(day: &str) -> Option<u64> {
    let d = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?;
    u64::try_from(d.and_hms_opt(0, 0, 0)?.and_utc().timestamp()).ok()
}

/// The reason of a file left for the next sync when the sync's budget ran out (T10).
pub const DEFERRED: &str = "deferred: the sync's time budget ran out; applied at the next sync";

/// Apply `paths` (changed since the last applied commit, plus files withheld before) at the
/// reader's head. `full`: every file (a rebuild, or a newly accepted roster). Past `deadline`
/// (the sync's 30 s budget, T10) the remaining files are withheld as [`DEFERRED`], so the next
/// sync applies them (withheld files are retried) and nothing is applied twice.
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply(
    team: &TeamPaths,
    store: &dyn Store,
    state: &mut State,
    reader: &Reader,
    mut paths: BTreeSet<String>,
    full: bool,
    now: u64,
    deadline: Option<std::time::Instant>,
) -> crate::Result<SyncReport> {
    let mut report = SyncReport {
        head: Some(reader.head.clone()),
        ..SyncReport::default()
    };
    let mut out: Vec<Withheld> = Vec::new();
    note_forge_removals(state, reader);
    let trusted = trust(reader, state, &mut out);
    let roster_changed = trusted.roster != state.roster;
    if full || roster_changed {
        paths.extend(reader.files.iter().cloned());
    }
    paths.extend(state.withheld.iter().map(|w| w.file.clone()));
    paths.extend(unconnected_cards(team, store, reader)?);
    // T98-003: a card line may be about a record this sync brings (a lead's word on a branch
    // is about every session of it), so the lines are read again after the records.
    // T98-002: a directive held until now may be the one another replaces.
    let any = |k: fn(&Kind) -> bool| (paths.iter()).any(|p| classify(p).is_some_and(|p| k(&p)));
    let (records, withdrawals, directives) = (
        any(|k| matches!(k, Kind::Packet { .. })),
        any(|k| matches!(k, Kind::Withdrawn { .. })),
        any(|k| matches!(k, Kind::Directive { .. })),
    );
    let again = |p: &&String| match classify(p) {
        Some(Kind::Cards { .. }) => records,
        Some(Kind::Directive { .. }) => directives,
        _ => false,
    };
    paths.extend(reader.files.iter().filter(again).cloned());
    // A signature's change is its file's change.
    let paths: BTreeSet<String> = paths
        .into_iter()
        .map(|p| {
            p.strip_suffix(sign::SIG_SUFFIX)
                .map_or(p.clone(), str::to_owned)
        })
        .collect();
    let mut kinds: Vec<(Kind, String)> = paths
        .iter()
        .filter_map(|p| classify(p).map(|k| (k, p.clone())))
        .collect();
    kinds.sort();
    reader.prefetch(kinds.iter().map(|(_, p)| p));
    // Withholds of identity files are known already; the rest come from the apply below.
    let identity_withheld: BTreeSet<String> = out.iter().map(|w| w.file.clone()).collect();
    let mut cards_done: BTreeSet<String> = BTreeSet::new();
    let mut roster_deferred = false;
    let mut new_directives: Vec<String> = Vec::new();
    for (kind, path) in kinds {
        if deadline.is_some_and(|d| std::time::Instant::now() >= d) {
            roster_deferred |= kind == Kind::Roster;
            out.push(withheld(&path, DEFERRED));
            continue;
        }
        let result = match &kind {
            _ if identity_withheld.contains(&path) => Ok(false),
            Kind::Identity { login } => match trusted.identities.get(login) {
                Some(identity) => apply_identity(store, identity, now).map(|_| true),
                None => Ok(false),
            },
            Kind::Roster => match &trusted.roster {
                Some(r) if roster_changed || full => {
                    apply_roster(team, store, r, now).map(|_| true)
                }
                _ => Ok(false),
            },
            Kind::Vocabulary => {
                apply_vocabulary(store, state, &trusted, reader, &path, now, &mut out)
            }
            Kind::Proposal => {
                verify_proposal(&trusted, reader, &path, &mut out);
                Ok(false)
            }
            Kind::Directive { id } => apply_directive(
                team,
                store,
                state,
                &trusted,
                reader,
                &path,
                id,
                now,
                &mut out,
                &mut new_directives,
            ),
            Kind::Packet { login, id } => apply_packet(
                store, state, &trusted, reader, &path, login, id, now, &mut out,
            ),
            Kind::ChatPiece { login, id } => apply_chat_piece(
                store, state, &trusted, reader, &path, login, id, now, &mut out,
            ),
            Kind::Withdrawn { login } => apply_withdrawn(
                team, store, state, &trusted, reader, &path, login, now, &mut out,
            ),
            Kind::Cards { login } => {
                if cards_done.insert(login.clone()) {
                    apply_cards(store, state, &trusted, reader, login, now, &mut out)
                } else {
                    Ok(false)
                }
            }
            Kind::TeamCard { id } => apply_team_card(
                team, store, state, &trusted, reader, &path, id, now, &mut out,
            ),
        };
        if result? {
            report.applied += 1;
        }
    }
    // T102-007: a pin or a link still names a withdrawn card, and writes its row again.
    let cards = state
        .withdrawn
        .iter()
        .filter_map(|w| w.strip_prefix("card:"));
    for key in cards.map(|id| format!("card:{}/{id}", team.hash)) {
        if store.node(&key)?.is_some_and(|n| n.live()) {
            expire(store, key, now)?;
        }
    }
    // T106-005: one withdrawn since is no news (a rebuild and a first sync read its file again).
    for key in new_directives {
        report.new_directives += u64::from(store.node(&key)?.is_some_and(|n| n.live()));
    }
    if records || withdrawals {
        count_works_on(store, now)?;
    }
    // A deferred roster is accepted again (and every file re-applied) by the next sync.
    if !roster_deferred {
        state.roster = trusted.roster.clone();
    }
    state.identities = trusted.identities.clone();
    state.merged = reader.history.merges();
    note_day(state, reader, now);
    out.sort_by(|a, b| a.file.cmp(&b.file));
    out.dedup_by(|a, b| a.file == b.file);
    // The withdrawals apply after what they withdraw: nobody has to read about it (T98-010).
    out.retain(|w| {
        !state.withdrawn.contains(&match classify(&w.file) {
            Some(Kind::Directive { id }) => format!("directive:{id}"),
            Some(Kind::TeamCard { id }) => format!("card:{id}"),
            Some(Kind::Packet { id, login } | Kind::ChatPiece { id, login }) => {
                format!("{login}/{id}")
            }
            _ => return true,
        })
    });
    state.withheld = out.clone();
    report.withheld = out;
    Ok(report)
}

fn expire(store: &dyn Store, key: String, now: u64) -> crate::Result<()> {
    store.apply(
        Batch {
            expire: vec![key],
            ..Batch::default()
        },
        now,
    )?;
    Ok(())
}

/// §3.5, T48-004: a key the forge listed for a login and no longer lists ends where this reader
/// noticed (the last commit it applied while the key was listed), unless the roster lists it.
fn note_forge_removals(state: &mut State, reader: &Reader) {
    let noticed = state
        .last_applied
        .clone()
        .unwrap_or_else(|| reader.head.clone());
    for (login, listed) in &state.forge_keys {
        let seen = state.forge_seen.entry(login.clone()).or_default();
        for fp in seen.iter().filter(|fp| !listed.contains(fp)) {
            (state.forge_ends)
                .entry(format!("{login} {fp}"))
                .or_insert_with(|| noticed.clone());
        }
        for fp in listed {
            if !seen.contains(fp) {
                seen.push(fp.clone());
            }
        }
    }
}

/// Days this reader keeps for the daily cap (one head per day).
const DAYS_KEPT: usize = 400;

/// T48-010: the head this reader applied today, for the daily cap's days.
fn note_day(state: &mut State, reader: &Reader, now: u64) {
    state.joined.get_or_insert_with(|| reader.head.clone());
    state.days.insert(crate::day_of(now), reader.head.clone());
    // shortcut: past DAYS_KEPT days, older packets fall back to their stated day (as before the
    // reader joined); keep more if a rebuild must re-count older ones exactly.
    while state.days.len() > DAYS_KEPT {
        if let Some((_, head)) = state.days.pop_first() {
            state.joined = Some(head);
        }
    }
}

/// The day a packet that exists from `at` counts toward its author's daily cap (T48-010): the
/// first day this reader's applied head held it, so a stated date moves nothing (nor a re-commit,
/// T48-014); today when it is new. What the reader found when it joined counts by its stated
/// day, never later than `now`.
fn cap_day(state: &State, history: &History, at: &[At], built_at: u64, now: u64) -> String {
    let joined = state.joined.as_deref().and_then(|j| history.at_of(j));
    if joined.is_none_or(|j| history.held(at, &[j])) {
        return crate::day_of(built_at.min(now));
    }
    // Each day's head descends from the day before's (`--ff-only`): the first one holding `at`.
    let days: Vec<(&String, At)> = (state.days.iter())
        .filter_map(|(day, head)| Some((day, history.at_of(head)?)))
        .collect();
    let first = days.partition_point(|(_, head)| !history.held(at, &[*head]));
    days.get(first)
        .map_or_else(|| crate::day_of(now), |(day, _)| (*day).clone())
}

fn apply_identity(store: &dyn Store, identity: &Identity, now: u64) -> crate::Result<()> {
    let mut b = Batch::default();
    let person = person_key(&identity.primary);
    let mut p = node(&person, NodeKind::Person, &identity.display, now);
    p.extra = json!({
        "login": identity.login,
        "keys": identity.keys.iter().map(|k| &k.fingerprint).collect::<Vec<_>>(),
        "email_hashes": identity.email_hashes,
    });
    b.nodes.push(p);
    for account in std::iter::once(&identity.primary).chain(&identity.accounts) {
        let host = host_of(account);
        if host.is_empty() {
            continue;
        }
        let login = login_of(account).unwrap_or_default();
        b.nodes.push(node(account, NodeKind::Account, login, now));
        b.nodes
            .push(node(&format!("forge:{host}"), NodeKind::Forge, host, now));
        b.edges
            .push(edge(&person, account, Relation::HasAccount, now));
        b.edges.push(edge(
            account,
            &format!("forge:{host}"),
            Relation::HostedOn,
            now,
        ));
    }
    store.apply(b, now)?;
    Ok(())
}

fn apply_roster(
    team: &TeamPaths,
    store: &dyn Store,
    roster: &Roster,
    now: u64,
) -> crate::Result<()> {
    let mut b = Batch::default();
    let team_key = team.key();
    let mut t = node(&team_key, NodeKind::Team, &roster.name, now);
    t.extra = json!({"version": roster.version, "scope": roster.scope});
    b.nodes.push(t);
    if let Some(org) = &roster.organization {
        let label = org.rsplit('/').next().unwrap_or(org);
        b.nodes.push(node(org, NodeKind::Organization, label, now));
        b.edges.push(edge(&team_key, org, Relation::MemberOf, now));
    }
    for (role, members) in [("lead", &roster.leads), ("member", &roster.members)] {
        for m in members {
            let person = person_key(&m.account);
            let login = login_of(&m.account).unwrap_or(&m.account);
            placeholder(store, &mut b, &person, NodeKind::Person, login, now);
            let mut e = edge(&person, &team_key, Relation::MemberOf, now);
            e.extra = json!({
                "role": role,
                "status": match m.status { MemberStatus::Active => "active", MemberStatus::Left => "left" },
                "since": m.since,
            });
            b.edges.push(e);
        }
    }
    store.apply(b, now)?;
    Ok(())
}

fn apply_vocabulary(
    store: &dyn Store,
    state: &mut State,
    trusted: &Trusted,
    reader: &Reader,
    path: &str,
    now: u64,
    out: &mut Vec<Withheld>,
) -> crate::Result<bool> {
    let old = state.vocabulary_version;
    let (found, why) = standing(reader, path, |v| {
        let lead = trusted.lead_key(&v.fp, &v.at)?;
        let vocab = match serde_json::from_slice::<Vocabulary>(&v.bytes) {
            Ok(v) if v.check().is_ok() => v,
            _ => return Err("malformed".into()),
        };
        if old.is_some_and(|old| vocab.version < old) {
            return Err("rolled back".into());
        }
        Ok((lead, vocab))
    });
    out.extend(why.map(|why| withheld(path, why)));
    let Some(((lead, vocab), _)) = found else {
        return Ok(false);
    };
    let mut b = Batch::default();
    for c in &vocab.concepts {
        let key = format!("concept:{}", c.slug);
        let mut n = node(&key, NodeKind::Concept, &c.label, now);
        n.origin = Origin::User;
        n.trust = Trust::Confirmed;
        n.author = Some(c.author.clone().unwrap_or_else(|| lead.clone()));
        n.text = c.definition.clone().unwrap_or_default();
        n.extra = json!({
            "status": match c.status { ConceptStatus::Active => "active", ConceptStatus::Retired => "retired" },
            "locked": c.locked,
            "aliases": c.aliases,
            "replaced_by": c.replaced_by,
            "since": c.since,
        });
        b.nodes.push(n);
    }
    for c in &vocab.concepts {
        if let Some(into) = &c.replaced_by
            && vocab.concept(into).is_some()
        {
            let mut e = edge(
                &format!("concept:{into}"),
                &format!("concept:{}", c.slug),
                Relation::Supersedes,
                now,
            );
            e.origin = Origin::User;
            e.trust = Trust::Confirmed;
            e.author = Some(lead.clone());
            e.packet = Some(merged_mark(&c.slug));
            b.edges.push(e);
        } else {
            // A merge undone (T98-009).
            store.expire_packet(&merged_mark(&c.slug), now)?;
        }
    }
    store.apply(b, now)?;
    state.vocabulary_version = Some(vocab.version);
    state.vocabulary = Some(vocab);
    Ok(true)
}

/// What names the edge a merge of `slug` makes, so that its undo finds it.
fn merged_mark(slug: &str) -> String {
    format!("merged:{slug}")
}

/// The verified vocabulary at this head (for packets and the CLI), if any.
pub(crate) fn read_vocabulary(reader: &Reader, trusted: &Trusted) -> Option<Vocabulary> {
    let (found, _) = standing(reader, VOCABULARY_FILE, |v| {
        trusted.lead_key(&v.fp, &v.at)?;
        serde_json::from_slice::<Vocabulary>(&v.bytes)
            .ok()
            .filter(|v| v.check().is_ok())
            .ok_or_else(|| "malformed".to_owned())
    });
    found.map(|(vocab, _)| vocab)
}

/// The standing version of the proposal at `path` (signed by its author's key live at its time).
fn verify_proposal(
    trusted: &Trusted,
    reader: &Reader,
    path: &str,
    out: &mut Vec<Withheld>,
) -> Option<crate::ConceptProposal> {
    let (found, why) = standing(reader, path, |v| {
        let p: crate::ConceptProposal =
            serde_json::from_slice(&v.bytes).map_err(|_| "malformed".to_owned())?;
        let login = login_of(&p.author).ok_or("malformed")?;
        trusted.member_key(login, &v.fp, &v.at)?;
        Ok(p)
    });
    out.extend(why.map(|why| withheld(path, why)));
    found.map(|(p, _)| p)
}

fn now_of(rfc3339: &str) -> u64 {
    chrono::DateTime::parse_from_rfc3339(rfc3339)
        .ok()
        .and_then(|t| u64::try_from(t.timestamp()).ok())
        .unwrap_or(0)
}

/// `f` over the clone's head with its signers verified, as a sync would (without applying).
fn with_trusted<T>(
    team: &TeamPaths,
    f: impl FnOnce(&Reader, &Trusted) -> crate::Result<T>,
) -> crate::Result<T> {
    let clone = team.clone_dir();
    let head = repo::rev_parse(&clone, "HEAD")?;
    let reader = Reader::open(&clone, &head)?;
    let mut state = State::load(team)?;
    note_forge_removals(&mut state, &reader);
    let trusted = trust(&reader, &state, &mut Vec::new());
    f(&reader, &trusted)
}

/// Every verified concept proposal at the clone's head (the lead's triage, TK4).
pub fn proposals(team: &TeamPaths, _now: u64) -> crate::Result<Vec<crate::ConceptProposal>> {
    with_trusted(team, |reader, trusted| {
        let mut found = Vec::new();
        for path in
            (reader.at_head.iter()).filter(|p| p.starts_with(PROPOSALS_DIR) && p.ends_with(".json"))
        {
            found.extend(verify_proposal(trusted, reader, path, &mut Vec::new()));
        }
        Ok(found)
    })
}

/// The verified vocabulary at the clone's head (a packet's `concepts`), if any.
pub fn vocabulary(team: &TeamPaths, _now: u64) -> crate::Result<Option<Vocabulary>> {
    with_trusted(team, |reader, trusted| Ok(read_vocabulary(reader, trusted)))
}

/// How many work records of `account` the team repository holds, withdrawn ones left out: the one
/// number every screen says (T98-007).
pub fn published(team: &TeamPaths, account: &str) -> u64 {
    let Ok(files) = repo::ls_tree(&team.clone_dir(), "HEAD") else {
        return 0;
    };
    let withdrawn = State::load(team).unwrap_or_default().withdrawn;
    let mine = |login: &str| Some(login) == login_of(account);
    (files.iter())
        .filter(|f| {
            matches!(classify(f), Some(Kind::Packet { login, id })
                if mine(&login) && !withdrawn.contains(&format!("{login}/{id}")))
        })
        .count() as u64
}

/// The records of one chat of `login` at `head`, withdrawn ones too (T106-001).
pub(crate) fn same_chat(
    clone: &Path,
    head: &str,
    login: &str,
    reference: &str,
) -> crate::Result<Vec<String>> {
    let files: Vec<String> = (repo::ls_tree(clone, head)?.into_iter())
        .filter(|f| matches!(classify(f), Some(Kind::Packet { login: l, .. }) if l == login))
        .collect();
    let found = repo::show_many(clone, head, &files)?;
    let mut ids: Vec<String> = (found.values())
        .filter_map(|b| serde_json::from_slice::<Packet>(b).ok())
        .filter(|p| p.session.reference == reference)
        .map(|p| p.id)
        .collect();
    ids.sort();
    Ok(ids)
}

/// The accepted roster at the clone's head (scope, role), if any.
pub fn roster(team: &TeamPaths, _now: u64) -> crate::Result<Option<Roster>> {
    with_trusted(team, |_, trusted| Ok(trusted.roster.clone()))
}

#[allow(clippy::too_many_arguments)]
fn apply_directive(
    team: &TeamPaths,
    store: &dyn Store,
    state: &State,
    trusted: &Trusted,
    reader: &Reader,
    path: &str,
    id: &str,
    now: u64,
    out: &mut Vec<Withheld>,
    new: &mut Vec<String>,
) -> crate::Result<bool> {
    // A lead's signed withdrawal retracts it for good (T48-009): the old bytes committed again
    // stay retracted.
    if state.withdrawn.contains(&format!("directive:{id}")) {
        return Ok(false);
    }
    let (found, why) = standing(reader, path, |v| {
        let directive = match std::str::from_utf8(&v.bytes)
            .ok()
            .map(crate::directive::parse)
        {
            Some(Ok(d)) if d.front.id == id => d,
            _ => return Err("malformed".into()),
        };
        let lead = trusted.lead_key(&v.fp, &v.at)?;
        if lead != directive.front.author {
            return Err("the author is not the signer".into());
        }
        if !state.allowed.iter().any(|a| a == id) {
            for text in [&directive.front.title, &directive.body] {
                if let Some(why) = hae_protocol::text::suspicious(text) {
                    return Err(format!(
                        "suspicious: {why} (`/team allow {id}` to accept it)"
                    ));
                }
            }
        }
        Ok((directive, lead))
    });
    out.extend(why.map(|why| withheld(path, why)));
    let Some(((directive, lead), _)) = found else {
        return Ok(false);
    };
    let front = &directive.front;
    let created = crate::directive::created_at(front).unwrap_or(0);
    let key = format!("directive:{id}");
    let was_live = state.known_directives.contains(&key)
        || matches!(store.node(&key), Ok(Some(n)) if n.expired_at.is_none());
    let mut b = Batch::default();
    let mut n = node(
        &key,
        NodeKind::Directive,
        &front.title,
        date_secs(&front.valid_from).unwrap_or(created),
    );
    n.text = directive.body.clone();
    n.origin = Origin::User;
    n.trust = Trust::Confirmed;
    n.author = Some(lead.clone());
    n.extra = json!({
        "priority": front.priority,
        "created": front.created,
        "valid_from": front.valid_from,
        "valid_to": front.valid_to,
        "applies_to": front.applies_to,
        "supersedes": front.supersedes,
    });
    b.nodes.push(n);
    let user_edge = |src: &str, dst: &str, relation| {
        let mut e = edge(src, dst, relation, now);
        e.origin = Origin::User;
        e.trust = Trust::Confirmed;
        e.author = Some(lead.clone());
        e
    };
    b.nodes.push(node(
        &lead,
        NodeKind::Account,
        login_of(&lead).unwrap_or(&lead),
        now,
    ));
    b.edges.push(user_edge(&lead, &key, Relation::Authored));
    for target in &front.applies_to {
        let dst = if target == "team" {
            team.key()
        } else if target.starts_with("repo:") {
            placeholder(
                store,
                &mut b,
                target,
                NodeKind::Repository,
                &repo_label(target),
                now,
            );
            target.clone()
        } else {
            target.clone()
        };
        b.edges.push(user_edge(&key, &dst, Relation::AppliesTo));
    }
    if let Some(old) = &front.supersedes {
        b.edges.push(user_edge(
            &key,
            &format!("directive:{old}"),
            Relation::Supersedes,
        ));
    }
    store.apply(b, now)?;
    if !was_live && crate::directive::live_at(front, now) && !state.muted.iter().any(|m| m == id) {
        new.push(key);
    }
    Ok(true)
}

/// The caps and shape a reader checks on a packet (§5.3, T1).
fn packet_ok(p: &Packet, id: &str, fp: &str) -> Result<(), &'static str> {
    use crate::packet::*;
    let path_ok = |path: &str| {
        !path.is_empty()
            && !path.starts_with('/')
            && !path.starts_with('~')
            && !path.contains('\\')
            && path
                .split('/')
                .all(|c| !c.is_empty() && c != "." && c != "..")
    };
    let n = |s: &str| s.chars().count();
    let fits = p.v == crate::FILE_VERSION
        && p.id == id
        && p.key == fp
        && p.touched.len() <= TOUCHED_MAX
        && p.commits.len() <= COMMITS_MAX
        && p.notes.len() <= NOTES_MAX
        && p.cards.len() <= CARDS_MAX
        && p.concepts.len() <= CONCEPTS_MAX
        && n(&p.session.title) <= TITLE_MAX
        && p.repository.key.starts_with("repo:")
        && [&p.repository.branch, &p.repository.base]
            .iter()
            .all(|b| b.as_deref().is_none_or(|b| n(b) <= TITLE_MAX))
        && chrono::NaiveDate::parse_from_str(&p.session.day, "%Y-%m-%d").is_ok()
        && p.touched
            .iter()
            .all(|t| path_ok(&t.path) && t.symbols.len() <= SYMBOLS_PER_FILE_MAX)
        && p.commits
            .iter()
            .all(|c| c.len() <= 64 && c.chars().all(|c| c.is_ascii_hexdigit()))
        && p.notes.iter().all(|note| {
            n(&note.label) <= NOTE_LABEL_MAX
                && note.evidence.len() <= EVIDENCE_PER_NOTE_MAX
                && note.evidence.iter().all(|e| path_ok(&e.path))
                && match (&note.text, p.level) {
                    (None, _) => true,
                    (Some(t), Level::Notes) => n(t) <= NOTE_TEXT_MAX,
                    (Some(_), crate::packet::Level::Work) => false,
                }
        });
    if fits { Ok(()) } else { Err("malformed") }
}

/// A version of the packet people/`login`/…/`id`.json, when it verifies for `login`: signed by a
/// key of the login live where the record exists, its author the login's verified account, within
/// the caps, and not dated in the future (T48-010).
fn verify_packet(
    trusted: &Trusted,
    v: &Version,
    login: &str,
    id: &str,
    now: u64,
) -> Result<Packet, String> {
    if v.bytes.len() > crate::packet::PACKET_MAX_BYTES {
        return Err("too large".into());
    }
    let identity = (trusted.identities.get(login)).ok_or("no verified identity")?;
    let p = match serde_json::from_slice::<Packet>(&v.bytes) {
        Ok(p) if p.author == identity.primary => p,
        _ => return Err("malformed".into()),
    };
    packet_ok(&p, id, &v.fp)?;
    // `built_at` is floored to the hour (audit F7): a packet is never from a later hour.
    if p.built_at > now + crate::packet::BUILT_AT_GRANULARITY {
        return Err("future".into());
    }
    trusted.member_key(login, &v.fp, &v.at)?;
    Ok(p)
}

/// The standing version of the packet file at `path`, and why its last state is not it.
fn packet_at(
    trusted: &Trusted,
    reader: &Reader,
    path: &str,
    now: u64,
) -> (Option<(Packet, Version)>, Option<String>) {
    let Some(Kind::Packet { login, id }) = classify(path) else {
        return (None, None);
    };
    standing(reader, path, |v| {
        verify_packet(trusted, v, &login, &id, now)
    })
}

/// The file that owns packet `id` ([`Reader::packet_owner`]); a contested id's owner is kept in
/// `state.claims`. `mine`: a file whose standing version is known already.
fn packet_owner(
    state: &mut State,
    trusted: &Trusted,
    reader: &Reader,
    id: &str,
    now: u64,
    mine: Option<(&str, &Version)>,
) -> Option<String> {
    let key = format!("id {id}");
    let (owner, contested) = reader.packet_owner(id, state.claims.get(&key), |f| match mine {
        Some((path, v)) if path == f => Some(reader.rank(v)),
        _ => standing_rank(trusted, reader, f, now),
    });
    if contested && let Some(owner) = &owner {
        state.claims.insert(key, owner.clone());
    }
    owner
}

#[allow(clippy::too_many_arguments)]
fn apply_packet(
    store: &dyn Store,
    state: &mut State,
    trusted: &Trusted,
    reader: &Reader,
    path: &str,
    login: &str,
    id: &str,
    now: u64,
    out: &mut Vec<Withheld>,
) -> crate::Result<bool> {
    if state.withdrawn.contains(&format!("{login}/{id}")) {
        // Its place among the chat's records still counts: an older one does not come back.
        if let (Some((p, v)), _) = packet_at(trusted, reader, path, now) {
            stands(store, state, trusted, reader, path, &p, &v, now)?;
        }
        return Ok(false);
    }
    let (found, why) = packet_at(trusted, reader, path, now);
    let applied = match found {
        Some((p, v)) => apply_packet_version(store, state, trusted, reader, path, &p, &v, now, out),
        None => Ok(false),
    };
    // After the refusals above (the first reason per file is the one shown).
    out.extend(why.map(|why| withheld(path, why)));
    applied
}

#[allow(clippy::too_many_arguments)]
fn apply_packet_version(
    store: &dyn Store,
    state: &mut State,
    trusted: &Trusted,
    reader: &Reader,
    path: &str,
    p: &Packet,
    v: &Version,
    now: u64,
    out: &mut Vec<Withheld>,
) -> crate::Result<bool> {
    let (id, login) = (&p.id, folder_login(path));
    let refuse = |out: &mut Vec<Withheld>, why: String| {
        out.push(withheld(path, why));
        Ok(false)
    };
    // One id, one author (T48-001, T48-014): the first standing record owns the id.
    if let Some(owner) = packet_owner(state, trusted, reader, id, now, Some((path, v)))
        && owner != path
    {
        return refuse(
            out,
            format!("packet id claimed by {}", folder_login(&owner)),
        );
    }
    // One session, one author (T48-007, T48-014): a session row belongs to the first standing
    // record naming its `session.ref`; a later one of another author is withheld.
    let ses = format!("ses:{}", p.session.reference);
    let row = store.node(&ses).ok().flatten().filter(Node::live);
    if let Some(row) = &row
        && row.author.as_deref() != Some(p.author.as_str())
    {
        // Theirs: the chat's first record of the row's author (published again, the row holds a
        // later one), and its standing record's rank.
        let author = row.author.as_deref().and_then(login_of).unwrap_or_default();
        let theirs = (state.records.get(&chat_key(author, p)))
            .map(|c| c.first.clone())
            .or_else(|| {
                let id = row.packet.as_deref()?;
                packet_owner(state, trusted, reader, id, now, None)
            })
            .and_then(|f| Some((reader.rank(&packet_at(trusted, reader, &f, now).0?.1), f)));
        let key = format!("ses {}", p.session.reference);
        let winner = match (&theirs, state.claims.get(&key)) {
            (None, _) => None,
            (Some((_, f)), Some(d)) if d == path || folder_login(d) == folder_login(f) => {
                Some(d.clone())
            }
            (Some(t), _) => Some(t.clone().min((reader.rank(v), path.to_owned())).1),
        };
        if let Some(w) = &winner {
            state.claims.insert(key, w.clone());
        }
        match (winner, theirs) {
            (Some(w), Some((_, theirs))) if w == path => {
                // Applied first (id order) but a later record: it gives the row back.
                let who = hae_protocol::text::visible(&p.author);
                out.push(withheld(&theirs, format!("session claimed by {who}")));
                if let Some(old) = &row.packet {
                    store.expire_packet(old, now)?;
                }
            }
            _ => {
                let who = hae_protocol::text::visible(row.author.as_deref().unwrap_or("?"));
                return refuse(out, format!("session claimed by {who}"));
            }
        }
    }
    // Re-applied (a new roster applies every file again): the rows are the same, the daily
    // count is not raised twice.
    if row.is_some_and(|n| n.packet.as_deref() == Some(id.as_str())) {
        stands(store, state, trusted, reader, path, p, v, now)?;
        return Ok(false);
    }
    let day = cap_day(state, &reader.history, &v.at, p.built_at, now);
    let max = state.max_packets_per_day();
    let count = state
        .packets_per_day
        .entry(format!("{login} {day}"))
        .or_default();
    if *count >= max {
        return refuse(out, "over the daily cap".into());
    }
    *count += 1;
    stands(store, state, trusted, reader, path, p, v, now)
}

/// `<login> <session ref>`, the chat of `p` in [`State::records`].
fn chat_key(login: &str, p: &Packet) -> String {
    format!("{login} {}", p.session.reference)
}

/// T106-001: a chat has one record, the newest its author published (by the commit that first
/// held it). `true` when that is `p`, whose rows are then written. Every other one is replaced:
/// its rows go and it never comes back, also when the newest is withdrawn; so a repository that
/// holds two of one chat (0.3.1-prerelease-5 published them so) shows one in every store.
#[allow(clippy::too_many_arguments)]
fn stands(
    store: &dyn Store,
    state: &mut State,
    trusted: &Trusted,
    reader: &Reader,
    path: &str,
    p: &Packet,
    v: &Version,
    now: u64,
) -> crate::Result<bool> {
    let login = folder_login(path);
    let key = chat_key(login, p);
    let mut chat = state.records.get(&key).cloned().unwrap_or(ChatRecords {
        newest: path.to_owned(),
        first: path.to_owned(),
    });
    let id_of = |f: &str| match classify(f) {
        Some(Kind::Packet { id, .. }) => id,
        _ => String::new(),
    };
    // Two of one commit: the later id. One id at two paths (a file moved by hand) is one record.
    let order = |f: &str| match f == path {
        true => Some((v.first(), p.id.clone())),
        false => (packet_at(trusted, reader, f, now).0).map(|(_, v)| (v.first(), id_of(f))),
    };
    let mine = order(path);
    if order(&chat.first).is_none_or(|first| mine.as_ref() < Some(&first)) {
        chat.first = path.to_owned();
    }
    let newest = order(&chat.newest);
    let stands = newest <= mine || newest.as_ref().is_some_and(|(_, id)| *id == p.id);
    let replaced = match stands {
        true => id_of(&chat.newest),
        false => p.id.clone(),
    };
    if stands {
        chat.newest = path.to_owned();
    }
    state.records.insert(key, chat);
    if stands && !state.withdrawn.contains(&format!("{login}/{}", p.id)) {
        let detail = p.built_at + u64::from(state.detail_days()) * 86_400 >= now;
        store.apply(packet_batch(store, p, detail), now)?;
    }
    // After the rows of the newest: the chat's own row is one of them now, and stays.
    if !stands || replaced != p.id {
        store.expire_packet(&replaced, now)?;
        state.withdrawn.insert(format!("{login}/{replaced}"));
    }
    Ok(stands)
}

/// The rank of the standing version of a record or a piece file (`None`: none stands).
fn standing_rank(trusted: &Trusted, reader: &Reader, path: &str, now: u64) -> Option<Rank> {
    let v = match classify(path) {
        Some(Kind::ChatPiece { .. }) => piece_at(trusted, reader, path, now).0.map(|(_, v)| v),
        _ => packet_at(trusted, reader, path, now).0.map(|(_, v)| v),
    };
    v.map(|v| reader.rank(&v))
}

/// A version of the piece people/`login`/chat/…/`id`.json, when it verifies for `login` (§8.3):
/// the checks of a record (a key of the login live where it exists, its author the login's
/// verified account, not dated in the future) and the piece's own shape.
fn verify_piece(
    trusted: &Trusted,
    v: &Version,
    login: &str,
    id: &str,
    now: u64,
) -> Result<crate::ChatPiece, String> {
    if v.bytes.len() > crate::chat::PIECE_MAX_BYTES {
        return Err("too large".into());
    }
    let identity = (trusted.identities.get(login)).ok_or("no verified identity")?;
    let p = match serde_json::from_slice::<crate::ChatPiece>(&v.bytes) {
        Ok(p) if p.author == identity.primary && p.id == id && p.key == v.fp => p,
        _ => return Err("malformed".into()),
    };
    crate::chat::piece_ok(&p)?;
    if p.built_at > now + crate::packet::BUILT_AT_GRANULARITY {
        return Err("future".into());
    }
    trusted.member_key(login, &v.fp, &v.at)?;
    Ok(p)
}

/// The standing version of the piece file at `path`, and why its last state is not it.
fn piece_at(
    trusted: &Trusted,
    reader: &Reader,
    path: &str,
    now: u64,
) -> (Option<(crate::ChatPiece, Version)>, Option<String>) {
    let Some(Kind::ChatPiece { login, id }) = classify(path) else {
        return (None, None);
    };
    standing(reader, path, |v| verify_piece(trusted, v, &login, &id, now))
}

/// CH8: one piece (§8.3), as a record is applied: withdrawn stays withdrawn, one id one owner,
/// a daily count of its own (`[A28]`: [`crate::chat::PIECES_PER_DAY`] an author, so a day of
/// pieces cannot stop the same person's records).
#[allow(clippy::too_many_arguments)]
fn apply_chat_piece(
    store: &dyn Store,
    state: &mut State,
    trusted: &Trusted,
    reader: &Reader,
    path: &str,
    login: &str,
    id: &str,
    now: u64,
    out: &mut Vec<Withheld>,
) -> crate::Result<bool> {
    if state.withdrawn.contains(&format!("{login}/{id}")) {
        return Ok(false);
    }
    let (found, why) = piece_at(trusted, reader, path, now);
    let applied = match found {
        Some((p, v)) => {
            let refuse = |out: &mut Vec<Withheld>, why: String| {
                out.push(withheld(path, why));
                Ok(false)
            };
            if let Some(owner) = packet_owner(state, trusted, reader, id, now, Some((path, &v)))
                && owner != path
            {
                refuse(
                    out,
                    format!("packet id claimed by {}", folder_login(&owner)),
                )
            } else if (store.node(&piece_key(id)).ok().flatten())
                .is_some_and(|n| n.live() && n.packet.as_deref() == Some(id))
            {
                // Re-applied (a new roster): the same rows, the count not raised twice.
                store.apply(piece_batch(store, &p), now)?;
                Ok(false)
            } else {
                // T61-006: the day this reader received the piece, never the day it claims.
                let day = cap_day(state, &reader.history, &v.at, now, now);
                let count = (state.packets_per_day)
                    .entry(format!("piece {login} {day}"))
                    .or_default();
                if *count >= crate::chat::PIECES_PER_DAY {
                    refuse(out, "over the daily cap of pieces".into())
                } else {
                    *count += 1;
                    store.apply(piece_batch(store, &p), now)?;
                    Ok(true)
                }
            }
        }
        None => Ok(false),
    };
    out.extend(why.map(|why| withheld(path, why)));
    applied
}

/// The key of a piece's node in the team store.
pub fn piece_key(id: &str) -> String {
    format!("mem:team/{id}")
}

/// The rows of one piece (§8.3): `mem:team/<id>` (`MemoryEntry`, origin `user`, trust
/// `confirmed`, `author`, `packet` = the id, so a withdrawal expires it), `about` its files,
/// `links` its card. The chat's title, day and reference stay in `extra`: a piece never makes or
/// relabels a session row (`[A17]`; [`crate::chat::origin`] resolves the reference at read time).
pub fn piece_batch(store: &dyn Store, p: &crate::ChatPiece) -> Batch {
    let mut b = Batch::default();
    let at = p.built_at;
    let key = piece_key(&p.id);
    let mine = |mut e: NewEdge| {
        e.packet = Some(p.id.clone());
        e.author = Some(p.author.clone());
        e.origin = Origin::User;
        e.trust = Trust::Confirmed;
        e.evidence.session = Some(p.id.clone());
        e
    };
    let label: String = p.text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut n = node(
        &key,
        NodeKind::MemoryEntry,
        &label.chars().take(60).collect::<String>(),
        at,
    );
    n.text = p.text.clone();
    n.origin = Origin::User;
    n.trust = Trust::Confirmed;
    n.author = Some(p.author.clone());
    n.packet = Some(p.id.clone());
    n.evidence.session = Some(p.id.clone());
    n.extra = json!({
        "piece": p.kind,
        "said_by": p.said_by,
        "session": p.session,
        "repository": p.repository,
        "card": p.card,
        "about": p.about,
    });
    b.nodes.push(n);
    let repo = &p.repository;
    let repo_id = repo.strip_prefix("repo:").unwrap_or(repo);
    for a in &p.about {
        let file = format!("file:{repo_id}:{}", a.path);
        placeholder(
            store,
            &mut b,
            &file,
            NodeKind::File,
            a.path.rsplit('/').next().unwrap_or(&a.path),
            at,
        );
        let mut e = mine(edge(&key, &file, Relation::About, at));
        e.evidence.path = Some(a.path.clone());
        e.evidence.start = a.start;
        e.evidence.end = a.end;
        b.edges.push(e);
    }
    if let Some(card) = &p.card {
        placeholder(store, &mut b, card, NodeKind::Card, card, at);
        b.edges.push(mine(edge(&key, card, Relation::Links, at)));
    }
    b.sort();
    b
}

/// `<login>` of `people/<login>/…`.
fn folder_login(path: &str) -> &str {
    path.split('/').nth(1).unwrap_or_default()
}

/// The rows [`packet_batch`] and its neighbours write. Raise it when they write more from the
/// same file: a store an older build filled applies every file once more at its next sync.
/// 1 (T100): a session's commits, its symbols, its base and head. 2 (T106): one record a chat.
pub(crate) const ROWS: u32 = 2;

/// The rows of one packet (§5.5 retention: `File`/`Symbol` rows and `touches` edges only when
/// `detail`). Rows only this packet makes carry its id (`expire_packet` withdraws them); shared
/// rows (repository, branch, commit, file, topic, card) do not.
fn packet_batch(store: &dyn Store, p: &Packet, detail: bool) -> Batch {
    let mut b = Batch::default();
    let at = p.built_at;
    let ses = format!("ses:{}", p.session.reference);
    let mine = |mut e: NewEdge| {
        e.packet = Some(p.id.clone());
        e.author = Some(p.author.clone());
        e.evidence.session = Some(p.id.clone());
        e
    };
    // A record with no card has no title (T98-005); the row still needs a name.
    let label = match (p.session.title.trim(), &p.repository.branch) {
        ("", Some(branch)) => format!("Work on {branch}"),
        ("", None) => format!("Work of {}", p.session.day),
        (title, _) => title.to_owned(),
    };
    let mut s = node(&ses, NodeKind::Session, &label, at);
    s.packet = Some(p.id.clone());
    s.author = Some(p.author.clone());
    s.evidence.session = Some(p.id.clone());
    s.extra = json!({
        "title": p.session.title,
        "day": p.session.day,
        "verdict": p.session.verdict,
        "repository": p.repository.key,
        "branch": p.repository.branch,
        "base": p.repository.base,
        "head": p.repository.head,
        "author": p.author,
        "level": p.level,
    });
    b.nodes.push(s);
    let repo = &p.repository.key;
    let repo_id = repo.strip_prefix("repo:").unwrap_or(repo);
    placeholder(
        store,
        &mut b,
        repo,
        NodeKind::Repository,
        &repo_label(repo),
        at,
    );
    b.edges.push(mine(edge(&ses, repo, Relation::WorksOn, at)));
    b.nodes.push(node(
        &p.author,
        NodeKind::Account,
        login_of(&p.author).unwrap_or(&p.author),
        at,
    ));
    if let Some(branch) = &p.repository.branch {
        let key = format!("branch:{repo_id}@{branch}");
        let mut n = node(&key, NodeKind::Branch, branch, at);
        n.extra = json!({"base": p.repository.base});
        b.nodes.push(n);
        b.edges.push(edge(&key, repo, Relation::InRepository, at));
        b.edges.push(mine(edge(&ses, &key, Relation::WorksOn, at)));
    }
    for sha in &p.commits {
        let key = format!("commit:{sha}");
        placeholder(
            store,
            &mut b,
            &key,
            NodeKind::Commit,
            &sha[..sha.len().min(12)],
            at,
        );
        b.edges.push(edge(&key, repo, Relation::InRepository, at));
        b.edges
            .push(mine(edge(&p.author, &key, Relation::Authored, at)));
        // T100-002: the session's own commits, or no reader gets from one to the other.
        let mut e = mine(edge(&ses, &key, Relation::Produced, at));
        e.extra = json!({"how": hae_knowledge::How::Listed.as_str()});
        b.edges.push(e);
    }
    for card in &p.cards {
        placeholder(store, &mut b, &card.key, NodeKind::Card, &card.key, at);
        let mut e = mine(edge(&ses, &card.key, Relation::Links, at));
        e.trust = card.trust;
        e.origin = match card.trust {
            Trust::Confirmed => Origin::User,
            _ => Origin::Det,
        };
        e.extra = json!({"by": card.by});
        b.edges.push(e);
    }
    for slug in &p.concepts {
        let key = format!("concept:{slug}");
        if matches!(store.node(&key), Ok(Some(n)) if n.expired_at.is_none()) {
            b.edges.push(mine(edge(&ses, &key, Relation::About, at)));
        }
    }
    for (i, note) in p.notes.iter().enumerate() {
        let text = note.text.clone().unwrap_or_default();
        if note.kind == "topic" {
            let Some(slug) = crate::vocabulary::slug_of(&note.label) else {
                continue;
            };
            let key = format!("topic:{slug}");
            let mut n = node(&key, NodeKind::Topic, &note.label, at);
            n.trust = Trust::Proposed;
            n.confidence = 0.5;
            b.nodes.push(n);
            let mut e = mine(edge(&ses, &key, Relation::About, at));
            e.trust = Trust::Proposed;
            b.edges.push(e);
            continue;
        }
        let kind = match note.kind.as_str() {
            "decision" => NodeKind::Decision,
            "problem" => NodeKind::Problem,
            "fact" => NodeKind::Fact,
            _ => continue,
        };
        let key = format!("{}:{}/{i}", kind.as_str(), p.id);
        let mut n = node(&key, kind, &note.label, at);
        n.text = text;
        n.trust = note.trust;
        n.packet = Some(p.id.clone());
        n.author = Some(p.author.clone());
        n.extra = json!({"evidence": note.evidence});
        b.nodes.push(n);
        let mut e = mine(edge(&key, &ses, Relation::Supports, at));
        e.trust = note.trust;
        b.edges.push(e);
    }
    if detail {
        for t in &p.touched {
            let key = format!("file:{repo_id}:{}", t.path);
            let mut n = node(
                &key,
                NodeKind::File,
                t.path.rsplit('/').next().unwrap_or(&t.path),
                at,
            );
            n.evidence.path = Some(t.path.clone());
            n.extra = json!({"repository": repo});
            b.nodes.push(n);
            let mut e = mine(edge(&ses, &key, Relation::Touches, at));
            e.extra = json!({"change": t.change});
            if t.more_symbols > 0 {
                e.extra["more_symbols"] = t.more_symbols.into();
            }
            b.edges.push(e);
            for symbol in &t.symbols {
                let sym = format!("sym:{repo_id}:{}::{symbol}", t.path);
                b.nodes.push(node(&sym, NodeKind::Symbol, symbol, at));
                b.edges.push(edge(&key, &sym, Relation::Defines, at));
                // T100-001: whose work the symbol's change was.
                b.edges.push(mine(edge(&ses, &sym, Relation::Touches, at)));
            }
        }
    }
    b.sort();
    b
}

/// `Person works_on Repository` with the packet count in `extra` (audit F12): the records that
/// stand, counted again after a sync that brought or withdrew one (T106-001).
fn count_works_on(store: &dyn Store, now: u64) -> crate::Result<()> {
    let mut counts: BTreeMap<(String, String), (u64, String)> = BTreeMap::new();
    for s in crate::kanban::nodes_of(store, &[NodeKind::Session])? {
        let text = |k: &str| s.extra.get(k).and_then(Value::as_str).unwrap_or_default();
        if let (Some(author), Some(_)) = (&s.author, &s.packet) {
            let of = (person_key(author), text("repository").to_owned());
            let (count, last) = counts.entry(of).or_default();
            *count += 1;
            *last = (*last).as_str().max(text("day")).to_owned();
        }
    }
    let mut b = Batch::default();
    for person in crate::kanban::nodes_of(store, &[NodeKind::Person])? {
        for (e, repo) in crate::kanban::neighbours(store, &person, Relation::WorksOn, true)? {
            let of = (person.key.clone(), repo.key);
            if e.extra.get("packets").is_some() && !counts.contains_key(&of) {
                store.unlink(e.id, now)?;
            }
        }
    }
    for ((person, repo), (count, last)) in counts {
        let mut e = edge(&person, &repo, Relation::WorksOn, now);
        e.extra = json!({"packets": count, "last_day": last});
        b.edges.push(e);
    }
    store.apply(b, now)?;
    Ok(())
}

/// A person's signed withdrawals (§5.4, T48-001, T48-009, T48-013). Authority over a record is
/// its author's (by verified key) or a lead's, and only a signed line uses it: a line of `login`
/// withdraws the packet whose id it names when `login` owns that packet (the owner's standing
/// record) or is a lead; a directive when `login` is a lead; a team card when `login` owns it or
/// is a lead. The lines are the union of every signed version the file ever had (an unsigned
/// overwrite, a truncation or a replay of older bytes loses none), each judged at the first
/// version that held it; a withdrawn record never comes back.
#[allow(clippy::too_many_arguments)]
fn apply_withdrawn(
    team: &TeamPaths,
    store: &dyn Store,
    state: &mut State,
    trusted: &Trusted,
    reader: &Reader,
    path: &str,
    login: &str,
    now: u64,
    out: &mut Vec<Withheld>,
) -> crate::Result<bool> {
    let account = trusted.identities.get(login).map(|i| i.primary.clone());
    let mut lines: Vec<(crate::Withdrawn, bool)> = Vec::new();
    let any = signed_lines(trusted, reader, path, login, out, |line, lead, _| {
        if let Ok(w) = serde_json::from_str(line) {
            lines.push((w, lead));
        }
    });
    for (w, lead) in lines {
        let id = &w.packet;
        if let Some(file) = packet_owner(state, trusted, reader, id, now, None) {
            let owner = folder_login(&file).to_owned();
            if (owner == login || lead)
                && !state.withdrawn.contains(&format!("{owner}/{id}"))
                && standing_rank(trusted, reader, &file, now).is_some()
            {
                state.withdrawn.insert(format!("{owner}/{id}"));
                store.expire_packet(id, now)?;
                // CH6: a piece is said text; withdrawn, its rows are deleted from this store
                // (its evidence session is the piece's id), not kept expired until the purge
                if file.contains(&format!("/{}/", crate::chat::CHAT_DIR)) {
                    store.forget_session(id, now)?;
                }
            }
        }
        let directive = format!("{}/{id}.md", crate::directive::DIRECTIVES_DIR);
        if lead
            && reader.files.contains(&directive)
            && state.withdrawn.insert(format!("directive:{id}"))
        {
            expire(store, format!("directive:{id}"), now)?;
        }
        let card = format!("cards/{id}.json");
        if reader.files.contains(&card)
            && !state.withdrawn.contains(&format!("card:{id}"))
            && (lead
                || team_card(state, trusted, reader, &card, id)
                    .0
                    .is_some_and(|c| Some(&c.author) == account.as_ref()))
        {
            state.withdrawn.insert(format!("card:{id}"));
            expire(store, format!("card:{}/{id}", team.hash), now)?;
        }
    }
    Ok(any)
}

/// The lines of an append-only file of `login` (T48-013): the union of every signed version it
/// ever had whose key was live for `login` at that version's time, each distinct line once with
/// whether `login` was a lead at the first version that held it, and that version's commits.
/// False when none verifies.
fn signed_lines(
    trusted: &Trusted,
    reader: &Reader,
    path: &str,
    login: &str,
    out: &mut Vec<Withheld>,
    mut line: impl FnMut(&str, bool, &[At]),
) -> bool {
    let versions = reader.versions(path);
    let mut why = versions.current.map(str::to_owned);
    let newest = versions.signed.len();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut any = false;
    for (i, v) in versions.signed.iter().enumerate() {
        if let Err(e) = trusted.member_key(login, &v.fp, &v.at) {
            if i + 1 == newest {
                why.get_or_insert(e);
            }
            continue;
        }
        any = true;
        let lead = trusted.is_lead(login, &v.at);
        for l in String::from_utf8_lossy(&v.bytes).lines() {
            if seen.insert(l.to_owned()) {
                line(l, lead, &v.at);
            }
        }
    }
    out.extend(why.map(|why| withheld(path, why)));
    any
}

/// Every `cards.<key8>.jsonl` of `login`, merged by time (two machines, one person; audit F11).
/// A line about a session counts when the session is the person's own (its row's author) or
/// the person is a lead; a line about a branch only from a lead (§8.1, §6.3; T48-006). T98-003: a
/// lead's line about a branch is their word on each session the branch had then and no card of
/// its own (what `/team triage` showed), and "no card" is read back too.
fn apply_cards(
    store: &dyn Store,
    state: &State,
    trusted: &Trusted,
    reader: &Reader,
    login: &str,
    now: u64,
    out: &mut Vec<Withheld>,
) -> crate::Result<bool> {
    let Some(identity) = trusted.identities.get(login) else {
        return Ok(false);
    };
    let own_session = |reference: &str| {
        matches!(store.node(&format!("ses:{reference}")),
            Ok(Some(n)) if n.live() && n.author.as_deref() == Some(identity.primary.as_str()))
    };
    let prefix = format!("people/{login}/cards.");
    let mut lines: Vec<(crate::CardLine, bool, Vec<At>)> = Vec::new();
    for path in reader
        .files
        .iter()
        .filter(|f| f.starts_with(&prefix) && f.ends_with(".jsonl"))
    {
        signed_lines(trusted, reader, path, login, out, |line, lead, at| {
            if let Ok(l) = serde_json::from_str::<crate::CardLine>(line)
                && l.by == identity.primary
                && match (&l.session, &l.branch) {
                    (Some(reference), _) => lead || own_session(reference),
                    (None, Some(_)) => lead,
                    (None, None) => true,
                }
            {
                lines.push((l, lead, at.to_vec()));
            }
        });
    }
    lines.sort_by_key(|(l, _, _)| l.at);
    // A lead's word on a branch is one on each session it is about (T98-003).
    let mut words: Vec<(crate::CardLine, bool)> = Vec::new();
    for (l, lead, at) in lines {
        let (None, Some(branch), true) = (&l.session, &l.branch, l.kind != CardLineKind::Unpin)
        else {
            words.push((l, lead));
            continue;
        };
        for reference in branch_sessions(store, state, &reader.history, branch, &at)? {
            let linked = (words.iter().rev())
                .find(|(w, _)| w.session.as_ref() == Some(&reference))
                .is_some_and(|(w, _)| w.kind == CardLineKind::Link);
            if !linked {
                let session = Some(reference);
                words.push((
                    crate::CardLine {
                        session,
                        ..l.clone()
                    },
                    lead,
                ));
            }
        }
        words.push((l, lead));
    }
    let lines = words;
    // The last word per link and per pin, and the sessions whose last word is "no card".
    let mut no_card: BTreeSet<String> = BTreeSet::new();
    let mut links: BTreeMap<(String, String), &crate::CardLine> = BTreeMap::new();
    let mut pins: BTreeMap<String, (&crate::CardLine, bool)> = BTreeMap::new();
    for (l, lead) in &lines {
        let src = l
            .session
            .as_ref()
            .map(|s| format!("ses:{s}"))
            .or_else(|| l.branch.as_ref().map(|b| format!("branch:{b}")));
        if let Some(src) = &src {
            match l.kind {
                CardLineKind::NoCard => _ = no_card.insert(src.clone()),
                CardLineKind::Link => _ = no_card.remove(src),
                _ => {}
            }
        }
        match (l.kind, src) {
            (CardLineKind::Pin, _) | (CardLineKind::Unpin, None) => {
                pins.insert(l.card.clone(), (l, *lead));
            }
            (CardLineKind::Link | CardLineKind::Unpin, Some(src)) if !l.card.is_empty() => {
                links.insert((src, l.card.clone()), l);
            }
            _ => {}
        }
    }
    let mut b = Batch::default();
    let account = &identity.primary;
    let confirmed = |mut e: NewEdge| {
        e.origin = Origin::User;
        e.trust = Trust::Confirmed;
        e.author = Some(account.clone());
        e
    };
    for ((src, card), l) in &links {
        placeholder(store, &mut b, card, NodeKind::Card, card, l.at);
        let mut e = confirmed(edge(src, card, Relation::Links, l.at));
        e.extra = json!({"by": "person", "at": l.at, "unlinked": l.kind == CardLineKind::Unpin});
        b.edges.push(e);
    }
    if !pins.is_empty() {
        b.nodes.push(node(account, NodeKind::Account, login, now));
    }
    for (card, (l, lead)) in &pins {
        placeholder(store, &mut b, card, NodeKind::Card, card, l.at);
        let mut e = confirmed(edge(account, card, Relation::Pinned, l.at));
        let lane = (l.kind == CardLineKind::Pin)
            .then(|| l.lane.clone())
            .flatten();
        // The signer's role when it was signed: what `kanban` ranks a pin by (T96-004).
        let role = if *lead { "lead" } else { "member" };
        e.extra = json!({"lane": lane, "at": l.at, "role": role});
        b.edges.push(e);
    }
    for key in no_card.iter().filter(|k| k.starts_with("ses:")) {
        if let Some(mut n) = store.node(key)?.filter(Node::live) {
            n.extra["no_card"] = true.into();
            b.nodes.push(again(n));
        }
    }
    store.apply(b, now)?;
    Ok(true)
}

/// A stored row as it would be written again.
pub fn again(n: Node) -> NewNode {
    NewNode {
        key: n.key,
        kind: n.kind,
        label: n.label,
        text: n.text,
        origin: n.origin,
        source: n.source,
        confidence: n.confidence,
        evidence: n.evidence,
        valid_from: n.valid_from,
        extra: n.extra,
        trust: n.trust,
        author: n.author,
        packet: n.packet,
    }
}

/// The `session.ref`s of the branch `<repo id>@<name>` a lead's word is about: their first record
/// was in the repository when the word was committed (`at`), so `/team triage` had shown them, and
/// none of their own states a card. Not a later chat of the same day (T106-006): on `main` that is
/// everybody's.
fn branch_sessions(
    store: &dyn Store,
    state: &State,
    history: &History,
    branch: &str,
    at: &[At],
) -> crate::Result<Vec<String>> {
    let Some(node) = (store.node(&format!("branch:{branch}"))?).filter(Node::live) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for (_, s) in crate::kanban::neighbours(store, &node, Relation::WorksOn, false)? {
        let Some(reference) = s.key.strip_prefix("ses:") else {
            continue;
        };
        let login = s.author.as_deref().and_then(login_of).unwrap_or_default();
        let shown = (state.records.get(&format!("{login} {reference}")))
            .is_some_and(|c| history.held(&history.versions(&c.first), at));
        let own_card = (crate::kanban::neighbours(store, &s, Relation::Links, true)?.iter())
            .any(|(e, _)| e.packet.is_some() && e.trust != Trust::Proposed);
        if shown && !own_card {
            out.push(reference.to_owned());
        }
    }
    Ok(out)
}

/// The team card at `path` (T48-015): its owner is its creator, the author of its first verified
/// version (by [`Reader::rank`], signed by that author's key live at its time; once decided, kept
/// in `state.claims`); a later version stands only when it names the same author and is signed by
/// that author's key or a lead's. Also why the file's last state is not what stands.
fn team_card(
    state: &mut State,
    trusted: &Trusted,
    reader: &Reader,
    path: &str,
    id: &str,
) -> (Option<crate::CardFile>, Option<String>) {
    let mut versions = reader.versions(path);
    versions.signed.sort_by_key(|v| reader.rank(v));
    let key = format!("card {id}");
    let (mut owner, mut found, mut last) = (state.claims.get(&key).cloned(), None, None);
    for v in &versions.signed {
        let step = (|| -> Result<crate::CardFile, String> {
            let card = match serde_json::from_slice::<crate::CardFile>(&v.bytes) {
                Ok(c) if c.id == id && c.title.chars().count() <= crate::cards::CARD_TITLE_MAX => c,
                _ => return Err("malformed".into()),
            };
            let author =
                trusted.member_key(login_of(&card.author).unwrap_or_default(), &v.fp, &v.at);
            match &owner {
                None => author.map(|()| card),
                Some(o) if *o != card.author => Err(format!(
                    "card claimed by {}",
                    hae_protocol::text::visible(o)
                )),
                Some(_) => match author {
                    Ok(()) => Ok(card),
                    Err(why) => trusted
                        .lead_key(&v.fp, &v.at)
                        .map(|_| card)
                        .map_err(|_| why),
                },
            }
        })();
        match step {
            Ok(card) => {
                owner.get_or_insert_with(|| card.author.clone());
                found = Some(card);
                last = None;
            }
            Err(why) => last = Some(why),
        }
    }
    if let Some(owner) = owner {
        state.claims.insert(key, owner);
    }
    (found, versions.current.map(str::to_owned).or(last))
}

#[allow(clippy::too_many_arguments)]
fn apply_team_card(
    team: &TeamPaths,
    store: &dyn Store,
    state: &mut State,
    trusted: &Trusted,
    reader: &Reader,
    path: &str,
    id: &str,
    now: u64,
    out: &mut Vec<Withheld>,
) -> crate::Result<bool> {
    if state.withdrawn.contains(&format!("card:{id}")) {
        return Ok(false);
    }
    let (card, why) = team_card(state, trusted, reader, path, id);
    out.extend(why.map(|why| withheld(path, why)));
    let Some(card) = card else {
        return Ok(false);
    };
    let key = format!("card:{}/{id}", team.hash);
    let mut n = node(&key, NodeKind::Card, &card.title, now_of(&card.created));
    n.origin = Origin::User;
    n.trust = Trust::Confirmed;
    n.author = Some(card.author.clone());
    n.text = card
        .body
        .chars()
        .take(crate::cards::CARD_BODY_MAX)
        .collect();
    n.extra = json!({
        "state": card.state,
        "labels": card.labels,
        "assignees": card.assignees,
        "repository": card.repository,
        "created": card.created,
        // CH4: kept as written; `cards::origin` resolves it only to the author's own chat.
        "from_session": card.from_session,
    });
    let at = n.valid_from;
    let mut b = Batch {
        nodes: vec![n],
        ..Batch::default()
    };
    // T78-001: the board and the map walk edges from the team, so a card with none is nowhere.
    b.edges
        .push(edge(&key, &team.key(), Relation::MemberOf, at));
    if let Some(repo) = &card.repository {
        placeholder(
            store,
            &mut b,
            repo,
            NodeKind::Repository,
            &repo_label(repo),
            at,
        );
        b.edges.push(edge(&key, repo, Relation::InRepository, at));
    }
    store.apply(b, now)?;
    Ok(true)
}

/// Cards a build before T78-001 applied with no edge: applied again by the next sync.
fn unconnected_cards(
    team: &TeamPaths,
    store: &dyn Store,
    reader: &Reader,
) -> crate::Result<Vec<String>> {
    let mut out = Vec::new();
    for path in &reader.files {
        if let Some(Kind::TeamCard { id }) = classify(path)
            && let Some(n) = store.node(&format!("card:{}/{id}", team.hash))?
            && n.expired_at.is_none()
            && store.edges_of(n.id)?.is_empty()
        {
            out.push(path.clone());
        }
    }
    Ok(out)
}
