//! Packets: one session's work record, what leaves a machine, exactly (docs/design/
//! KNOWLEDGE-CORE-2.md §5.3, §5.4; audit F7, F8, F18, F19). Types and caps: TK0, FROZEN. The
//! builder, the refusal and the `--view` text: TK2.
//!
//! A packet never holds, by construction: prompt or answer text, tool output, the session id,
//! absolute paths, paths outside the repository or refused by the walk, file contents,
//! environment values, token counts, usage, turn counts, start or end times, per-turn timings,
//! machine or host names, the model id, the provider. The schema has no field for any of them.

use serde::{Deserialize, Serialize};

/// A packet file above this is refused at publish time and withheld at sync.
pub const PACKET_MAX_BYTES: usize = 64 * 1024;
pub const TOUCHED_MAX: usize = 200;
pub const COMMITS_MAX: usize = 50;
pub const NOTES_MAX: usize = 30;
pub const CARDS_MAX: usize = 20;
pub const CONCEPTS_MAX: usize = 30;
pub const SYMBOLS_PER_FILE_MAX: usize = 20;
/// `session.title`, `repository.branch`, `repository.base` (characters).
pub const TITLE_MAX: usize = 100;
/// A note's `label` (characters).
pub const NOTE_LABEL_MAX: usize = 100;
/// A note's `text`, filled only at level `notes` (characters).
pub const NOTE_TEXT_MAX: usize = 300;
pub const EVIDENCE_PER_NOTE_MAX: usize = 5;
/// `built_at` is rounded down to the hour (audit F7).
pub const BUILT_AT_GRANULARITY: u64 = 3_600;
/// A packet's path in the repository: `people/<login>/packets/<yyyy>/<mm>/<id>.json` (+ `.sig`).
pub const PACKETS_DIR: &str = "packets";

/// What a packet may carry (`team.level`, the person's choice only).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Labels only (the default).
    #[default]
    Work,
    /// Also the model tier's 300-character note texts.
    Notes,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Packet {
    /// [`crate::FILE_VERSION`].
    pub v: u32,
    /// UUID v7, made at build time.
    pub id: String,
    /// `acct:<host>/<login>`.
    pub author: String,
    /// Fingerprint of the signing key (`SHA256:…`).
    pub key: String,
    pub level: Level,
    /// Unix seconds, rounded down to the hour.
    pub built_at: u64,
    pub session: PacketSession,
    pub repository: PacketRepository,
    /// At most [`TOUCHED_MAX`], repository-relative, walk-accepted.
    pub touched: Vec<Touched>,
    /// This session's commits on the branch (full SHAs), at most [`COMMITS_MAX`].
    pub commits: Vec<String>,
    pub cards: Vec<PacketCard>,
    /// Vocabulary slugs the session's topics aligned to (det; audit F8).
    pub concepts: Vec<String>,
    pub notes: Vec<Note>,
}

impl Packet {
    /// T133-004: what `/team publish --yes` sends back of the record that was shown: all of it
    /// but its id and its time, which every build makes anew.
    pub fn view_hash(&self) -> String {
        let mut shown = serde_json::to_value(self).unwrap_or_default();
        if let Some(fields) = shown.as_object_mut() {
            fields.remove("id");
            fields.remove("built_at");
        }
        crate::cards::confirm_hash(&[&shown.to_string()])
    }

    /// The card a screen names the record by: a decided one before a proposed one (T106-006).
    pub fn main_card(&self) -> Option<&PacketCard> {
        let decided = |c: &&PacketCard| c.trust != hae_knowledge::Trust::Proposed;
        self.cards.iter().find(decided).or(self.cards.first())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PacketSession {
    /// `s:` + 16 hex of sha256(team hash ‖ session id) (audit F19).
    #[serde(rename = "ref")]
    pub reference: String,
    /// The title of the card the session is linked to (structural or confirmed), scrubbed, at
    /// most [`TITLE_MAX`]; `""` without one. Never the chat's own title: it is made of the
    /// person's prompt (T98-005).
    pub title: String,
    /// The session's local date, `YYYY-MM-DD`.
    pub day: String,
    /// The last turn's verdict class, or `None`.
    pub verdict: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PacketRepository {
    /// `repo:<repo id>`.
    pub key: String,
    pub branch: Option<String>,
    pub base: Option<String>,
    pub head: Option<String>,
}

/// How a session met a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Edited,
    Created,
    Deleted,
    Read,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Touched {
    pub path: String,
    pub change: Change,
    pub symbols: Vec<String>,
    /// How many more the chat changed in the file, past [`SYMBOLS_PER_FILE_MAX`] (T107-009).
    #[serde(default, skip_serializing_if = "none")]
    pub more_symbols: u32,
}

fn none(n: &u32) -> bool {
    *n == 0
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PacketCard {
    /// A card key.
    pub key: String,
    pub trust: hae_knowledge::Trust,
    /// `branch`, `pr`, `commit` (structural), `person` (confirmed), `proposer` (proposed).
    pub by: String,
}

/// A model tier's or the person's label (`kind`: `topic`, `decision`, `problem`, `fact`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub kind: String,
    pub label: String,
    pub trust: hae_knowledge::Trust,
    /// Only at level `notes`, at most [`NOTE_TEXT_MAX`]; `None` otherwise.
    pub text: Option<String>,
    pub evidence: Vec<NoteEvidence>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteEvidence {
    pub path: String,
    pub start: Option<u32>,
    pub end: Option<u32>,
}

/// What the builder reads besides the project store (§5.3, §5.4). The session id is used only
/// for the salted `session.ref` and to find the session's rows; it never leaves.
#[derive(Debug, Clone)]
pub struct PacketInput<'a> {
    pub session: &'a str,
    pub team_hash: &'a str,
    /// `acct:<host>/<login>`.
    pub author: &'a str,
    pub key_fingerprint: &'a str,
    pub level: Level,
    /// `team.redact`: path globs removed from `touched` and `commits`.
    pub redact: &'a [String],
    /// `team.redact_labels`: regexes removed from labels and titles.
    pub redact_labels: &'a [String],
    /// The config's secrets for `scrub`.
    pub secrets: &'a [String],
    /// The verified vocabulary, for `concepts` (exact normalised label or alias).
    pub vocabulary: Option<&'a crate::Vocabulary>,
    /// The roster's scope: no packet outside it (audit F5).
    pub scope: &'a crate::Scope,
    /// Where the chat's work ended (T109-002); `None`: the branch it started on, as stored.
    pub ended: Option<&'a hae_knowledge::extract::git::Ended>,
    pub now: u64,
}

/// Why no packet was built or published: shown as one line (`/team publish`).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    /// The session's repository is not in the roster's scope (or has no remote): never asks.
    #[error("outside the team's scope")]
    OutOfScope,
    /// git did not answer in time (T132-002): whether the repository is in scope is not known.
    #[error("git did not answer in time, so this folder's repository could not be read: try again")]
    GitSlow,
    /// Nothing to record (no repository, no touched file, no commit).
    #[error("nothing to publish")]
    Empty,
    /// The credential-shape scanner found something: not published (§5.3).
    #[error("refused: {0}")]
    Finding(String),
    /// Above a cap after trimming.
    #[error("too large: {0}")]
    TooLarge(String),
    #[error("{0}")]
    Store(String),
}

/// Build the packet of `input.session` from the project store, never from the session file.
///
/// What it reads (all keys of the project store): `ses:<id>`, its `works_on` edges to
/// the `Repository` and `Branch` (TK1; base and head from the branch's `extra`; `input.ended`
/// comes before that branch, T109-002), its turns'
/// calls' `touches` edges (one that states a change, CH2: created or edited; else read), the
/// symbols its turns touched, the last turn's verdict,
/// `Topic groups Session` and the `Decision`/`Problem`/`Fact` nodes that `support` its turns,
/// its live `links` edges to cards (the linked card's title is the record's), and the commits it
/// made or that carry what it wrote (T98-004).
/// Every string is scrubbed, cut to its cap and passed to the credential-shape scanner (a
/// finding refuses the packet); `team.redact` globs drop paths; `team.redact_labels` regexes
/// are cut out of titles and labels; at level `work` no note has text.
pub fn build(
    project: &dyn hae_knowledge::Store,
    input: &PacketInput<'_>,
) -> Result<Packet, Refusal> {
    use hae_knowledge::{CHANGE_KEY, NodeKind, Relation};
    use std::collections::BTreeSet;
    let store = |e: hae_knowledge::KnowledgeError| Refusal::Store(e.to_string());
    let session = (project.node(&format!("ses:{}", input.session)))
        .map_err(store)?
        .filter(|n| n.expired_at.is_none())
        .ok_or(Refusal::Empty)?;
    let globs = {
        let mut set = globset::GlobSetBuilder::new();
        for g in input.redact {
            let glob = globset::GlobBuilder::new(g)
                .literal_separator(false)
                .build()
                .map_err(|e| Refusal::Store(format!("{} {g:?}: {e}", crate::NEVER_FILES)))?;
            set.add(glob);
        }
        set.build().map_err(|e| Refusal::Store(e.to_string()))?
    };
    let label_res = (input.redact_labels.iter())
        .map(|r| {
            regex::Regex::new(r)
                .map_err(|e| Refusal::Store(format!("{} {r:?}: {e}", crate::NEVER_WORDS)))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let clean = |text: &str, max: usize| -> String {
        let mut t = hae_protocol::text::scrub(text, input.secrets);
        for re in &label_res {
            t = re.replace_all(&t, "").into_owned();
        }
        let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
        t.chars().take(max).collect()
    };
    // Neighbours of a node: (edge, other node, the edge leaves this node).
    let around =
        |id: i64| -> Result<Vec<(hae_knowledge::Edge, hae_knowledge::Node, bool)>, Refusal> {
            let mut out = Vec::new();
            for e in project.edges_of(id).map_err(store)? {
                let out_going = e.src == id;
                let other = if out_going { e.dst } else { e.src };
                if let Some(n) = project.node_by_id(other).map_err(store)?
                    // What the chat touched stays its work when the file is not in the folder now
                    // (another branch checked out, or deleted since): T102-004.
                    && (n.expired_at.is_none()
                        || (out_going
                            && e.relation == Relation::Touches
                            && matches!(n.kind, NodeKind::File | NodeKind::Symbol)))
                {
                    out.push((e, n, out_going));
                }
            }
            Ok(out)
        };
    let near = around(session.id)?;
    let repo = (near.iter())
        .find(|(e, n, o)| *o && e.relation == Relation::WorksOn && n.kind == NodeKind::Repository)
        .map(|(_, n, _)| n.clone());
    let Some(repo) = repo.filter(|r| input.scope.contains(&r.key)) else {
        return Err(Refusal::OutOfScope);
    };
    let branch = (near.iter())
        .find(|(e, n, o)| *o && e.relation == Relation::WorksOn && n.kind == NodeKind::Branch)
        .map(|(_, n, _)| n.clone());
    let text_of =
        |v: &serde_json::Value, k: &str| v.get(k).and_then(|x| x.as_str()).map(str::to_owned);
    let mut touched: std::collections::BTreeMap<String, Change> = Default::default();
    let mut symbols: std::collections::BTreeMap<String, BTreeSet<String>> = Default::default();
    // The store of a chat read before CH2, or with `knowledge.chats` off: a call that changes
    // files is known, what it changed is not.
    let mut unsaid: BTreeSet<String> = BTreeSet::new();
    let mut facts = false;
    let mut notes: Vec<Note> = Vec::new();
    let mut topics: Vec<(String, String)> = Vec::new();
    let mut last_turn: Option<(u32, Option<String>)> = None;
    let mut end = session.observed_at.max(session.valid_from);
    let turn_number = |key: &str| key.rsplit('/').next().and_then(|n| n.parse::<u32>().ok());
    let note_of = |n: &hae_knowledge::Node, kind: &str, evidence: Vec<NoteEvidence>| Note {
        kind: kind.to_owned(),
        label: clean(&n.label, NOTE_LABEL_MAX),
        trust: hae_knowledge::Trust::Proposed,
        text: (input.level == Level::Notes && !n.text.trim().is_empty())
            .then(|| clean(&n.text, NOTE_TEXT_MAX)),
        evidence,
    };
    for (e, n, o) in &near {
        if !*o && e.relation == Relation::Groups && n.kind == NodeKind::Topic {
            topics.push((n.label.clone(), n.key.clone()));
            notes.push(note_of(n, "topic", Vec::new()));
        }
    }
    for (_, turn, _) in near
        .iter()
        .filter(|(e, n, o)| *o && e.relation == Relation::Contains && n.kind == NodeKind::Turn)
    {
        end = end.max(turn.observed_at).max(turn.valid_from);
        let number = turn_number(&turn.key).unwrap_or(0);
        let mut verdict = None;
        for (e, n, o) in around(turn.id)? {
            match (e.relation, n.kind, o) {
                (Relation::Contains, NodeKind::Call, true) => {
                    end = end.max(n.valid_from);
                    let changes = text_of(&n.extra, "call_class").as_deref() == Some("change")
                        && n.extra.get("is_error").and_then(|v| v.as_bool()) != Some(true);
                    for (e, file, o) in around(n.id)? {
                        if o && e.relation == Relation::Touches
                            && file.kind == NodeKind::File
                            && let Some(path) = file.key.strip_prefix("file:")
                        {
                            let stated = text_of(&e.extra, CHANGE_KEY);
                            facts |= stated.is_some();
                            let change = match stated.as_deref() {
                                Some("created") => Change::Created,
                                Some("deleted") => Change::Deleted,
                                Some(_) => Change::Edited,
                                None => Change::Read,
                            };
                            if changes && stated.is_none() {
                                unsaid.insert(path.to_owned());
                            }
                            // Created and then edited is a new file; edited and then read, edited.
                            let weight = |c: Change| match c {
                                Change::Read => 0,
                                Change::Edited => 1,
                                Change::Deleted => 2,
                                Change::Created => 3,
                            };
                            let slot = touched.entry(path.to_owned()).or_insert(change);
                            if weight(change) > weight(*slot) {
                                *slot = change;
                            }
                        }
                    }
                }
                (Relation::Touches, NodeKind::Symbol, true) => {
                    if let Some((path, qual)) =
                        (n.key.strip_prefix("sym:")).and_then(|k| k.split_once("::"))
                    {
                        let qual = qual.split_once('#').map_or(qual, |(q, _)| q);
                        (symbols.entry(path.to_owned()).or_default())
                            .insert(clean(qual, NOTE_LABEL_MAX));
                    }
                }
                (Relation::Contains, NodeKind::Verdict, true) => {
                    verdict = text_of(&n.extra, "class").or_else(|| Some(n.label.clone()));
                }
                (
                    Relation::Supports,
                    kind @ (NodeKind::Decision | NodeKind::Problem | NodeKind::Fact),
                    false,
                ) if !notes
                    .iter()
                    .any(|x| x.label == clean(&n.label, NOTE_LABEL_MAX)) =>
                {
                    let evidence = around(n.id)?
                        .into_iter()
                        .filter(|(e, s, o)| {
                            *o && e.relation == Relation::Supports && s.kind == NodeKind::Span
                        })
                        .filter_map(|(_, s, _)| span_evidence(&s.key))
                        .take(EVIDENCE_PER_NOTE_MAX)
                        .collect();
                    notes.push(note_of(&n, kind.as_str(), evidence));
                }
                _ => {}
            }
        }
        if last_turn.as_ref().is_none_or(|(t, _)| number >= *t) {
            last_turn = Some((number, verdict));
        }
    }
    let path_ok = |p: &str| {
        !p.starts_with('/')
            && !p.starts_with('~')
            && p != hae_knowledge::OUTSIDE
            && !p.contains('\\')
            && p.split('/').all(|c| !c.is_empty() && c != "." && c != "..")
            && !globs.is_match(p)
    };
    let mut commits: Vec<(u64, String)> = Vec::new();
    let mut commit = |n: &hae_knowledge::Node| {
        if let Some(sha) = n.key.strip_prefix("commit:")
            && sha.len() <= 64
            && sha.chars().all(|c| c.is_ascii_hexdigit())
        {
            commits.push((n.valid_from, sha.to_owned()));
        }
    };
    // T133-003: a commit whose every changed file is kept out (`team.redact`) is not named.
    let redacted = |n: &hae_knowledge::Node| -> Result<bool, Refusal> {
        let mut files: Vec<String> =
            serde_json::from_value(n.extra[hae_knowledge::OTHER_FILES_KEY].clone())
                .unwrap_or_default();
        for (e, file, o) in around(n.id)? {
            if o && e.relation == Relation::Touches
                && let Some(path) = file.key.strip_prefix("file:")
            {
                files.push(path.to_owned());
            }
        }
        Ok(!files.is_empty() && files.iter().all(|p| globs.is_match(p)))
    };
    // Those it made, and those that hold what it wrote whoever committed it (CH2). A `probable` one
    // is a guess and stays here, unless some of the chat's lines are proven in it (AR1): then its id
    // goes, and only that. One guessed from a file kept out of the record (`team.redact`) stays.
    for (e, n, o) in &near {
        if *o && e.relation == Relation::Produced && n.kind == NodeKind::Commit {
            facts = true;
            let partly = hae_knowledge::prov::partly(&e.extra).is_some() && {
                let paths = hae_knowledge::prov::guessed_paths(&e.extra);
                !paths.is_empty() && paths.iter().all(|p| path_ok(p))
            };
            if (e.trust != hae_knowledge::Trust::Proposed || partly) && !redacted(n)? {
                commit(n);
            }
        }
    }
    // Without those facts, the commits dated inside a session that changed files.
    if !facts
        && !unsaid.is_empty()
        && let Some(history) = project.node("history:.").map_err(store)?
    {
        for (e, n, o) in around(history.id)? {
            if o && e.relation == Relation::Contains
                && n.kind == NodeKind::Commit
                && (session.valid_from..=end).contains(&n.valid_from)
                && !redacted(&n)?
            {
                commit(&n);
            }
        }
    }
    commits.sort();
    let commits: Vec<String> = commits
        .into_iter()
        .map(|(_, s)| s)
        .rev()
        .take(COMMITS_MAX)
        .rev()
        .collect();
    if !facts {
        for path in unsaid {
            touched.insert(path, Change::Edited);
        }
    }
    let mut kept: Vec<Touched> = Vec::new();
    for (path, change) in touched
        .into_iter()
        .filter(|(p, _)| path_ok(p))
        .take(TOUCHED_MAX)
    {
        let mut symbols: Vec<String> = match change {
            Change::Edited | Change::Created => {
                (symbols.remove(&path).unwrap_or_default().into_iter())
                    .filter(|q| !q.is_empty())
                    .collect()
            }
            Change::Read | Change::Deleted => Vec::new(),
        };
        let more_symbols = symbols.len().saturating_sub(SYMBOLS_PER_FILE_MAX) as u32;
        symbols.truncate(SYMBOLS_PER_FILE_MAX);
        kept.push(Touched {
            path: clean(&path, 1_000),
            change,
            symbols,
            more_symbols,
        });
    }
    let touched = kept;
    if touched.is_empty() && commits.is_empty() {
        return Err(Refusal::Empty);
    }
    let cards: Vec<PacketCard> = near
        .iter()
        .filter(|(e, n, o)| *o && e.relation == Relation::Links && n.kind == NodeKind::Card)
        .map(|(e, n, _)| PacketCard {
            key: n.key.clone(),
            trust: e.trust,
            by: text_of(&e.extra, "by").unwrap_or_else(|| {
                match e.trust {
                    hae_knowledge::Trust::Structural => "branch",
                    hae_knowledge::Trust::Confirmed => "person",
                    hae_knowledge::Trust::Proposed => "proposer",
                }
                .to_owned()
            }),
        })
        .take(CARDS_MAX)
        .collect();
    let mut concepts: Vec<String> = Vec::new();
    if let Some(vocab) = input.vocabulary {
        for (label, key) in &topics {
            let slug_words = key.strip_prefix("topic:").unwrap_or(key).replace('-', " ");
            if let Some(c) = vocab.resolve(label).or_else(|| vocab.resolve(&slug_words))
                && c.status == crate::ConceptStatus::Active
                && !concepts.contains(&c.slug)
            {
                concepts.push(c.slug.clone());
            }
        }
    }
    concepts.truncate(CONCEPTS_MAX);
    notes.truncate(NOTES_MAX);
    let ended = match input.ended {
        Some(ended) => ended.clone(),
        None => branch.map_or_else(Default::default, |b| hae_knowledge::extract::git::Ended {
            base: text_of(&b.extra, "base"),
            head: text_of(&b.extra, "head"),
            branch: Some(b.label),
        }),
    };
    // The person's own link first, then the branch's.
    let title = (near.iter())
        .filter(|(e, n, o)| *o && e.relation == Relation::Links && n.kind == NodeKind::Card)
        .filter(|(e, n, _)| e.trust != hae_knowledge::Trust::Proposed && n.label != n.key)
        .min_by_key(|(e, _, _)| e.trust != hae_knowledge::Trust::Confirmed)
        .map(|(_, card, _)| clean(&card.label, TITLE_MAX))
        .unwrap_or_default();
    let packet = Packet {
        v: crate::FILE_VERSION,
        id: uuid::Uuid::now_v7().to_string(),
        author: input.author.to_owned(),
        key: input.key_fingerprint.to_owned(),
        level: input.level,
        built_at: input.now - input.now % BUILT_AT_GRANULARITY,
        session: PacketSession {
            reference: session_ref(input.team_hash, input.session),
            title,
            day: crate::day_of(session.valid_from),
            verdict: last_turn.and_then(|(_, v)| v).map(|v| clean(&v, 40)),
        },
        repository: PacketRepository {
            key: repo.key.clone(),
            branch: ended.branch.map(|b| clean(&b, TITLE_MAX)),
            base: ended.base.map(|b| clean(&b, TITLE_MAX)),
            head: ended
                .head
                .filter(|h| h.len() <= 64 && h.chars().all(|c| c.is_ascii_hexdigit())),
        },
        touched,
        commits,
        cards,
        concepts,
        notes,
    };
    if let Some(finding) = findings(&packet).into_iter().next() {
        return Err(Refusal::Finding(finding));
    }
    let size = serde_json::to_vec_pretty(&packet).map_or(usize::MAX, |b| b.len() + 1);
    if size > PACKET_MAX_BYTES {
        return Err(Refusal::TooLarge(format!(
            "{size} bytes, above {PACKET_MAX_BYTES}"
        )));
    }
    Ok(packet)
}

/// `span:<path>:<start>-<end>` as a note's evidence.
fn span_evidence(key: &str) -> Option<NoteEvidence> {
    let rest = key.strip_prefix("span:")?;
    let (path, range) = rest.rsplit_once(':')?;
    let (start, end) = range.split_once('-')?;
    Some(NoteEvidence {
        path: path.to_owned(),
        start: start.parse().ok(),
        end: end.parse().ok(),
    })
}

/// The credential-shape scanner of the skills store (credential names, network endpoints) over
/// every string of the packet: a finding refuses the packet (§5.3), it is not masked.
pub fn findings(packet: &Packet) -> Vec<String> {
    let mut text = vec![
        packet.session.title.clone(),
        packet.repository.branch.clone().unwrap_or_default(),
        packet.repository.base.clone().unwrap_or_default(),
    ];
    for t in &packet.touched {
        text.push(t.path.clone());
        text.extend(t.symbols.iter().cloned());
    }
    for n in &packet.notes {
        text.push(n.label.clone());
        text.extend(n.text.clone());
        text.extend(n.evidence.iter().map(|e| e.path.clone()));
    }
    let file = hae_skills::bundle::File {
        path: "packet.txt".into(),
        bytes: text.join("\n").into_bytes(),
        executable: false,
    };
    hae_skills::scan_files(&[file])
        .findings
        .into_iter()
        .filter(|f| {
            f.what.starts_with("credential named") || f.what.starts_with("network endpoint")
        })
        .map(|f| f.what)
        .collect()
}

/// The packet exactly as it would leave (`/team publish --view`, `v` at the ask): the bytes that
/// are signed and pushed.
pub fn view(packet: &Packet) -> String {
    crate::repo::json_bytes(packet)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default()
}

/// `s:` + 16 hex of sha256(team hash ‖ session id) (audit F19).
pub fn session_ref(team_hash: &str, session: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(team_hash.as_bytes());
    h.update(session.as_bytes());
    format!("s:{}", &format!("{:x}", h.finalize())[..16])
}

/// What a record says a chat did (T106-001): two records of one chat with the same are one to a
/// person. Not what a later turn or the model tier adds with no work: the verdict, the labels, a
/// proposal, a file only read.
pub fn work(p: &Packet) -> String {
    use sha2::{Digest, Sha256};
    let touched: Vec<_> = (p.touched.iter())
        .filter(|t| t.change != Change::Read)
        .collect();
    let cards: Vec<_> = (p.cards.iter())
        .filter(|c| c.trust != hae_knowledge::Trust::Proposed)
        .map(|c| &c.key)
        .collect();
    let of = (
        &p.repository.key,
        &p.repository.branch,
        touched,
        &p.commits,
        cards,
    );
    let bytes = serde_json::to_vec(&of).unwrap_or_default();
    format!("{:x}", Sha256::digest(&bytes))
}

/// The repository path of a packet: `people/<login>/packets/<yyyy>/<mm>/<id>.json`, the year and
/// month of `built_at` in UTC.
pub fn packet_path(login: &str, built_at: u64, id: &str) -> String {
    let at = chrono::DateTime::from_timestamp(i64::try_from(built_at).unwrap_or(0), 0)
        .unwrap_or_default();
    format!(
        "people/{login}/{PACKETS_DIR}/{}/{id}.json",
        at.format("%Y/%m")
    )
}
