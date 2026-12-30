//! The proposer (docs/design/KNOWLEDGE-CORE-2.md §6.2; audit F1, F3): which card a session
//! belongs to, without a model, as a plain weighted vote. Signatures: TK0, FROZEN; bodies, the
//! `pub const` weights and thresholds (`SHARE_MIN`, `SCORE_MIN`, the class weights, the proposed
//! fraction, the normalisation) tuned on the fixture's leave-one-out: TK4.
//!
//! It runs at `TurnFinished` of a session with no structural or confirmed link (never again once
//! one exists) and in `hae team triage` over the team store.
//!
//! **The vote.** The features of a session `s`: each touched file, its folders from depth 2, each
//! touched symbol, the branch prefix (before the first digit or `/`) and the distinctive words of
//! its title and turns. The voters are the other sessions on `s`'s repository (the project
//! store's and the team store's packets); a voter's similarity is the sum over shared features of
//! the class weight times the feature's inverse frequency among the voters, so a feature
//! everybody shares is worth little. Each voter spreads that similarity over the cards it links
//! to, once per card (one voter, one vote), weighted by the link's trust ([`PROPOSED_FRACTION`]
//! for a proposed link). The card's words matching `s`'s ([`TEXT_WEIGHT`]) and a `#n` the branch
//! or a commit names ([`REF_WEIGHT`]) add to it; cards `s` rejected get nothing. A card's score
//! is divided by `1 + NORM · ln(1 + sessions linked)`. The output keeps a card only when its
//! share of the total is at least [`SHARE_MIN`] and its score at least [`SCORE_MIN`].
//!
//! Rows read: those of `kanban.rs`'s contract, plus a session's `touches` (`File`: the path is
//! `evidence.path`, else the key after `file:`; `Symbol`: the label), its `contains` turns (and
//! their calls' `touches`, the project store's shape), its neighbouring `Commit`s (labels, for
//! `#n`), and its outgoing `links` (`extra.rejected: true` is a rejection by the session).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use hae_knowledge::{Node, NodeKind, Relation, Store, Trust};
use serde_json::Value;

use crate::kanban::{branch_name, card_repository, neighbours, nodes_of, session_row};
use crate::views::{Evaluation, ProposalRow, TopicCount, Triage, TriageGroup};

/// Proposals returned at most.
pub const TOP: usize = 3;
/// Reasons kept per proposal (`extra.reasons`).
pub const REASONS_MAX: usize = 4;
/// A proposal nobody answered leaves triage after this many days (§6.3).
pub const EXPIRE_DAYS: u64 = 30;

/// A card's share of the total score below this makes no proposal.
pub const SHARE_MIN: f32 = 0.3;
/// A card's raw score below this makes no proposal (a high share of nothing says nothing).
pub const SCORE_MIN: f32 = 1.0;
/// Class weights of the shared features.
pub const FILE_WEIGHT: f32 = 1.0;
pub const FOLDER_WEIGHT: f32 = 0.25;
pub const SYMBOL_WEIGHT: f32 = 1.5;
pub const PREFIX_WEIGHT: f32 = 0.5;
pub const WORD_WEIGHT: f32 = 0.3;
/// What a proposed link of a voter is worth against a structural or confirmed one.
pub const PROPOSED_FRACTION: f32 = 0.25;
/// The weight of a word of the session found in a card's title or body head, by its inverse
/// frequency among the candidates.
pub const TEXT_WEIGHT: f32 = 1.0;
/// A `#n` named by the session's branch or a commit, for the card numbered `n`.
pub const REF_WEIGHT: f32 = 3.0;
/// The normalisation by card size: `score / (1 + NORM · ln(1 + linked sessions))`.
pub const NORM: f32 = 1.0;
/// Voters read at most (the newest first).
pub const VOTERS_MAX: usize = 2_000;

/// One proposal: a card with its share of the score, the raw score and the reasons.
#[derive(Debug, Clone, PartialEq)]
pub struct Proposal {
    pub card: String,
    pub share: f32,
    pub score: f32,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Class {
    File,
    Folder,
    Symbol,
    Prefix,
    Word,
}

impl Class {
    fn weight(self) -> f32 {
        match self {
            Class::File => FILE_WEIGHT,
            Class::Folder => FOLDER_WEIGHT,
            Class::Symbol => SYMBOL_WEIGHT,
            Class::Prefix => PREFIX_WEIGHT,
            Class::Word => WORD_WEIGHT,
        }
    }

    fn reason(self, value: &str) -> String {
        match self {
            Class::File => format!("same file {value}"),
            Class::Folder => format!("same folder {value}"),
            Class::Symbol => format!("same symbol {value}"),
            Class::Prefix => format!("same branch prefix {value}"),
            Class::Word => format!("similar words: {value}"),
        }
    }
}

/// What the vote reads of one session.
#[derive(Debug, Default, Clone)]
struct Features {
    key: String,
    repo: Option<String>,
    feats: BTreeSet<(Class, String)>,
    words: BTreeSet<String>,
    refs: BTreeSet<u64>,
    /// Card key → the best trust of the session's live links to it.
    links: BTreeMap<String, Trust>,
    rejected: BTreeSet<String>,
}

impl Features {
    fn anchored(&self) -> bool {
        self.links.values().any(|t| *t != Trust::Proposed)
    }
}

fn read(store: &dyn Store, session: &Node) -> crate::Result<Features> {
    let mut f = Features {
        key: session.key.clone(),
        ..Features::default()
    };
    // A teammate's record states its title; the label of one without is this reader's own words.
    let title = session.extra.get("title").and_then(Value::as_str);
    words_into(title.unwrap_or(&session.label), &mut f.words);
    for (_, n) in neighbours(store, session, Relation::WorksOn, true)? {
        match n.kind {
            NodeKind::Repository => f.repo = Some(n.key.clone()),
            NodeKind::Branch => {
                let name = branch_name(&n);
                refs_into(&name, &mut f.refs);
                if let Some(p) = prefix(&name) {
                    f.feats.insert((Class::Prefix, p));
                }
            }
            _ => {}
        }
    }
    for (e, n) in neighbours(store, session, Relation::Links, true)? {
        if n.kind != NodeKind::Card {
            continue;
        }
        if e.extra.get("rejected").and_then(Value::as_bool) == Some(true) {
            f.rejected.insert(n.key.clone());
            continue;
        }
        let t = f.links.entry(n.key.clone()).or_insert(e.trust);
        if e.trust.rank() > t.rank() {
            *t = e.trust;
        }
    }
    touched(store, session, &mut f)?;
    for (_, turn) in neighbours(store, session, Relation::Contains, true)? {
        if turn.kind != NodeKind::Turn {
            continue;
        }
        words_into(&turn.label, &mut f.words);
        for (_, call) in neighbours(store, &turn, Relation::Contains, true)? {
            if call.kind == NodeKind::Call {
                touched(store, &call, &mut f)?;
            }
        }
    }
    for e in store.edges_of(session.id)? {
        let other = if e.src == session.id { e.dst } else { e.src };
        if e.valid_to.is_none()
            && let Some(c) = store
                .node_by_id(other)?
                .filter(|n| n.kind == NodeKind::Commit)
        {
            refs_into(&c.label, &mut f.refs);
        }
    }
    for w in &f.words {
        f.feats.insert((Class::Word, w.clone()));
    }
    Ok(f)
}

fn touched(store: &dyn Store, from: &Node, f: &mut Features) -> crate::Result<()> {
    for (_, n) in neighbours(store, from, Relation::Touches, true)? {
        match n.kind {
            NodeKind::File => {
                let path = (n.evidence.path.clone())
                    .unwrap_or_else(|| n.key.strip_prefix("file:").unwrap_or(&n.key).to_owned());
                let parts: Vec<&str> = path.split('/').collect();
                for depth in 2..parts.len() {
                    f.feats.insert((Class::Folder, parts[..depth].join("/")));
                }
                f.feats.insert((Class::File, path));
            }
            NodeKind::Symbol => {
                f.feats.insert((Class::Symbol, n.label.clone()));
            }
            _ => {}
        }
    }
    Ok(())
}

/// The branch prefix: the name before the first digit or `/`, without a trailing separator.
fn prefix(branch: &str) -> Option<String> {
    let end = branch
        .find(|c: char| c.is_ascii_digit() || c == '/')
        .unwrap_or(branch.len());
    let p = branch[..end].trim_end_matches(['-', '_', '.']);
    (!p.is_empty()).then(|| p.to_ascii_lowercase())
}

/// The numbers a branch name or a commit message names in a recognised form (§6.1): `#n`,
/// `issue-n`, `gh-n`, `n-…`, `…/n-…`, `…-n`.
fn refs_into(text: &str, out: &mut BTreeSet<u64>) {
    static FORMS: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = FORMS.get_or_init(|| {
        regex::Regex::new(r"(?i)(?:#|\bissue-|\bgh-|^|/)(\d{1,7})(?:-|$)|#(\d{1,7})\b|-(\d{1,7})$")
            .expect("a fixed pattern")
    });
    for c in re.captures_iter(text) {
        if let Some(n) = (1..=3)
            .find_map(|i| c.get(i))
            .and_then(|m| m.as_str().parse().ok())
        {
            out.insert(n);
        }
    }
}

/// §6.1 rule 1: the card a branch names structurally (`card:<repo id>#<n>`): exactly one number
/// in a recognised form; a branch naming two is ambiguous and names none.
pub fn branch_card(repository: &str, branch: &str) -> Option<String> {
    let id = repository.strip_prefix("repo:")?;
    if id.starts_with("local/") {
        return None;
    }
    let mut refs = BTreeSet::new();
    refs_into(branch, &mut refs);
    let mut it = refs.into_iter();
    match (it.next(), it.next()) {
        (Some(n), None) => Some(format!("card:{id}#{n}")),
        _ => None,
    }
}

const STOP: &[&str] = &[
    "the", "and", "for", "with", "this", "that", "from", "into", "when", "what", "which", "not",
    "are", "was", "but", "fix", "add", "use", "make", "can", "should", "would", "about", "have",
    "has", "its", "our", "your", "you", "all", "any", "one", "now", "then", "there", "here",
];

fn words_into(text: &str, out: &mut BTreeSet<String>) {
    for w in text.split(|c: char| !c.is_alphanumeric()) {
        let w = w.to_lowercase();
        if w.chars().count() >= 3
            && !w.chars().all(|c| c.is_ascii_digit())
            && !STOP.contains(&w.as_str())
        {
            out.insert(w);
        }
    }
}

/// The sessions of `repo` in `store` (incoming `works_on`), newest first.
fn sessions_of(store: &dyn Store, repo: &str) -> crate::Result<Vec<Node>> {
    let Some(r) = store.node(repo)?.filter(Node::live) else {
        return Ok(Vec::new());
    };
    let mut out: Vec<Node> = neighbours(store, &r, Relation::WorksOn, false)?
        .into_iter()
        .map(|(_, n)| n)
        .filter(|n| n.kind == NodeKind::Session)
        .collect();
    out.sort_by(|a, b| b.valid_from.cmp(&a.valid_from).then(a.key.cmp(&b.key)));
    Ok(out)
}

/// The open cards of `repo` the team store knows outside any link: the `Issue`s and
/// `PullRequest`s `in_repository` it and the cards `same_as` them, and cards `in_repository` it.
fn cards_of(store: &dyn Store, repo: &str) -> crate::Result<Vec<Node>> {
    let Some(r) = store.node(repo)?.filter(Node::live) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for (_, n) in neighbours(store, &r, Relation::InRepository, false)? {
        match n.kind {
            NodeKind::Card => out.push(n),
            NodeKind::Issue | NodeKind::PullRequest => {
                for (_, c) in neighbours(store, &n, Relation::SameAs, false)? {
                    if c.kind == NodeKind::Card {
                        out.push(c);
                    }
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

fn closed(card: &Node) -> bool {
    card.extra.get("state").and_then(Value::as_str) == Some("closed")
        || card.extra.get("merged").and_then(Value::as_bool) == Some(true)
}

/// The full ranking of the cards for `s` (no thresholds), best first, ignoring `s`'s own links.
fn rank(
    stores: &[&dyn Store],
    s: &Features,
    cards: &dyn Fn(&str) -> Option<Node>,
) -> crate::Result<Vec<Proposal>> {
    let Some(repo) = s.repo.as_deref() else {
        return Ok(Vec::new());
    };
    let mut voters: Vec<Features> = Vec::new();
    let mut candidates: BTreeMap<String, Node> = BTreeMap::new();
    for store in stores {
        for n in sessions_of(*store, repo)?.into_iter().take(VOTERS_MAX) {
            if n.key == s.key {
                continue;
            }
            voters.push(read(*store, &n)?);
        }
        for c in cards_of(*store, repo)? {
            candidates.entry(c.key.clone()).or_insert(c);
        }
    }
    for v in &voters {
        for card in v.links.keys() {
            if !candidates.contains_key(card)
                && let Some(c) = cards(card)
            {
                candidates.insert(card.clone(), c);
            }
        }
    }
    candidates.retain(|k, c| {
        !closed(c) && !s.rejected.contains(k) && card_repository(c).is_none_or(|r| r == repo)
    });
    // T102-012: a team-only card is never closed; a pin says it is done.
    for store in stores {
        for key in candidates.keys().cloned().collect::<Vec<_>>() {
            let pin = crate::kanban::pins(*store, &key)?.into_iter().next();
            if pin.is_some_and(|(lane, _)| lane == crate::views::Lane::Done) {
                candidates.remove(&key);
            }
        }
    }
    if candidates.is_empty() {
        return Ok(Vec::new());
    }
    // Inverse frequency of each feature of `s` among the voters.
    let n = voters.len().max(1) as f32;
    let idf: HashMap<&(Class, String), f32> = s
        .feats
        .iter()
        .map(|f| {
            let df = voters.iter().filter(|v| v.feats.contains(f)).count() as f32;
            (f, ((n + 1.0) / df.max(1.0)).ln())
        })
        .collect();
    let mut score: BTreeMap<&str, f32> = BTreeMap::new();
    let mut why: BTreeMap<&str, BTreeMap<String, f32>> = BTreeMap::new();
    let mut linked: BTreeMap<&str, u32> = BTreeMap::new();
    for v in &voters {
        let shared: Vec<(&(Class, String), f32)> = (s.feats.iter())
            .filter(|f| v.feats.contains(*f))
            .map(|f| (f, f.0.weight() * idf[f]))
            .collect();
        let sim: f32 = shared.iter().map(|(_, w)| w).sum();
        let cards: Vec<(&String, &Trust)> = (v.links.iter())
            .filter(|(c, _)| candidates.contains_key(*c))
            .collect();
        for (card, _) in &cards {
            *linked.entry(card.as_str()).or_default() += 1;
        }
        if sim <= 0.0 || cards.is_empty() {
            continue;
        }
        let k = cards.len() as f32;
        for (card, trust) in cards {
            let worth = if *trust == Trust::Proposed {
                PROPOSED_FRACTION
            } else {
                1.0
            };
            let vote = sim * worth / k;
            *score.entry(card.as_str()).or_default() += vote;
            let reasons = why.entry(card.as_str()).or_default();
            for ((class, value), w) in &shared {
                *reasons.entry(class.reason(value)).or_default() += vote * w / sim;
            }
        }
    }
    // The card's own words and number.
    let card_words: BTreeMap<&str, BTreeSet<String>> = candidates
        .iter()
        .map(|(k, c)| {
            let mut w = BTreeSet::new();
            words_into(&c.label, &mut w);
            words_into(&c.text.chars().take(300).collect::<String>(), &mut w);
            (k.as_str(), w)
        })
        .collect();
    let m = candidates.len() as f32;
    for (key, words) in &card_words {
        let shared: Vec<&String> = s.words.intersection(words).collect();
        if !shared.is_empty() {
            let text: f32 = shared
                .iter()
                .map(|w| {
                    let df = card_words.values().filter(|ws| ws.contains(*w)).count() as f32;
                    TEXT_WEIGHT * (1.0 + m / df.max(1.0)).ln()
                })
                .sum();
            *score.entry(key).or_default() += text;
            let named: Vec<&str> = shared.iter().take(3).map(|w| w.as_str()).collect();
            // Say where the words are (T119-005).
            let mut title = BTreeSet::new();
            words_into(&candidates[*key].label, &mut title);
            let place = match named.iter().filter(|w| title.contains(**w)).count() {
                0 => "text matches",
                n if n == named.len() => "title matches",
                _ => "title and text match",
            };
            why.entry(key)
                .or_default()
                .insert(format!("{place} {}", named.join(", ")), text);
        }
        if let Some(n) = candidates.get(*key).and_then(crate::kanban::card_number)
            && s.refs.contains(&n)
        {
            *score.entry(key).or_default() += REF_WEIGHT;
            why.entry(key)
                .or_default()
                .insert(format!("names #{n}"), REF_WEIGHT);
        }
    }
    let mut out: Vec<Proposal> = score
        .into_iter()
        .filter(|(_, sc)| *sc > 0.0)
        .map(|(card, sc)| {
            let size = linked.get(card).copied().unwrap_or(0) as f32;
            let sc = sc / (1.0 + NORM * (1.0 + size).ln());
            let mut reasons: Vec<(String, f32)> =
                why.remove(card).unwrap_or_default().into_iter().collect();
            reasons.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
            Proposal {
                card: card.to_owned(),
                share: 0.0,
                score: sc,
                reasons: reasons
                    .into_iter()
                    .take(REASONS_MAX)
                    .map(|(r, _)| r)
                    .collect(),
            }
        })
        .collect();
    let total: f32 = out.iter().map(|p| p.score).sum();
    for p in &mut out {
        p.share = p.score / total;
    }
    out.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.card.cmp(&b.card)));
    Ok(out)
}

fn above(ranked: Vec<Proposal>) -> Vec<Proposal> {
    ranked
        .into_iter()
        .filter(|p| p.share >= SHARE_MIN && p.score >= SCORE_MIN)
        .take(TOP)
        .collect()
}

/// The top proposals for `session` (a node key of `project`, or of `team` for a packet's
/// session), above both thresholds; empty when the session has a structural or confirmed link.
pub fn propose(
    project: &dyn Store,
    team: Option<&dyn Store>,
    session: &str,
) -> crate::Result<Vec<Proposal>> {
    let (home, node) = match project.node(session)?.filter(Node::live) {
        Some(n) => (project, n),
        None => match team {
            Some(t) => match t.node(session)?.filter(Node::live) {
                Some(n) => (t, n),
                None => return Ok(Vec::new()),
            },
            None => return Ok(Vec::new()),
        },
    };
    let s = read(home, &node)?;
    if s.anchored() {
        return Ok(Vec::new());
    }
    let mut stores: Vec<&dyn Store> = vec![project];
    stores.extend(team);
    let lookup = |key: &str| -> Option<Node> {
        stores
            .iter()
            .rev()
            .find_map(|st| st.node(key).ok().flatten().filter(Node::live))
    };
    Ok(above(rank(&stores, &s, &lookup)?))
}

/// Leave-one-out over the structural and confirmed links of the team store.
pub fn evaluate(team: &dyn Store, now: u64) -> crate::Result<Evaluation> {
    let lookup = |key: &str| team.node(key).ok().flatten().filter(Node::live);
    let (mut links, mut top1, mut top3) = (0u64, 0u64, 0u64);
    for session in nodes_of(team, &[NodeKind::Session])? {
        let s = read(team, &session)?;
        let truth: Vec<&String> = (s.links.iter())
            .filter(|(_, t)| **t != Trust::Proposed)
            .map(|(c, _)| c)
            .collect();
        if truth.is_empty() {
            continue;
        }
        let ranked = rank(&[team], &s, &lookup)?;
        for card in truth {
            links += 1;
            let at = ranked.iter().position(|p| &p.card == card);
            top1 += u64::from(at == Some(0));
            top3 += u64::from(at.is_some_and(|i| i < TOP));
        }
    }
    let frac = |n: u64| {
        if links == 0 {
            0.0
        } else {
            n as f32 / links as f32
        }
    };
    Ok(Evaluation {
        top1: frac(top1),
        top3: frac(top3),
        links,
        at: now,
        dropped: false,
    })
}

/// The triage view: a lead's (`own: None`) or a member's own sessions (`own: Some(account)`).
pub fn triage(team: &dyn Store, own: Option<&str>, now: u64) -> crate::Result<Triage> {
    let lookup = |key: &str| team.node(key).ok().flatten().filter(Node::live);
    let horizon = now.saturating_sub(EXPIRE_DAYS * 86_400);
    let mut groups: BTreeMap<(String, Option<String>), TriageGroup> = BTreeMap::new();
    let mut topics: BTreeMap<String, (String, BTreeSet<String>)> = BTreeMap::new();
    for session in nodes_of(team, &[NodeKind::Session])? {
        for (e, t) in neighbours(team, &session, Relation::About, true)? {
            if t.kind == NodeKind::Topic && e.trust == Trust::Proposed {
                let norm = t.label.trim().to_lowercase();
                let entry = topics
                    .entry(norm)
                    .or_insert_with(|| (t.label.clone(), BTreeSet::new()));
                entry.1.insert(session.key.clone());
            }
        }
        if own.is_some_and(|a| session.author.as_deref() != Some(a))
            || session.extra.get("no_card").and_then(Value::as_bool) == Some(true)
            || session.valid_from < horizon
        {
            continue;
        }
        let s = read(team, &session)?;
        if s.anchored() {
            continue;
        }
        let mut proposals = above(rank(&[team], &s, &lookup)?);
        if proposals.is_empty() {
            // The author's machine read the chat, this one never does (T98-005): the cards its
            // record proposes stand where this store has nothing to say.
            let stated: Vec<&String> = s.links.keys().take(TOP).collect();
            proposals = (stated.iter())
                .map(|card| Proposal {
                    card: (*card).clone(),
                    share: 1.0 / stated.len() as f32,
                    score: SCORE_MIN,
                    reasons: vec!["proposed on the author's machine".to_owned()],
                })
                .collect();
        }
        if proposals.is_empty() {
            continue;
        }
        let (row, repo) = session_row(team, &session)?;
        let Some(repo) = repo else { continue };
        let group = groups
            .entry((repo.clone(), row.branch.clone()))
            .or_insert_with(|| TriageGroup {
                repository: repo,
                branch: row.branch.clone(),
                sessions: Vec::new(),
                proposals: Vec::new(),
            });
        group.sessions.push(row);
        for p in proposals {
            match group.proposals.iter_mut().find(|r| r.card == p.card) {
                Some(r) if r.score >= p.score => {}
                Some(r) => {
                    (r.share, r.score, r.reasons) = (p.share, p.score, p.reasons);
                }
                None => group.proposals.push(ProposalRow {
                    title: lookup(&p.card).map(|c| c.label).unwrap_or_default(),
                    card: p.card,
                    share: p.share,
                    score: p.score,
                    reasons: p.reasons,
                }),
            }
        }
    }
    let groups = groups
        .into_values()
        .map(|mut g| {
            g.proposals
                .sort_by(|a, b| b.score.total_cmp(&a.score).then(a.card.cmp(&b.card)));
            g.proposals.truncate(TOP);
            g
        })
        .collect();
    let mut topics: Vec<TopicCount> = topics
        .into_values()
        .map(|(label, s)| TopicCount {
            label,
            sessions: s.len() as u64,
        })
        .collect();
    topics.sort_by(|a, b| b.sessions.cmp(&a.sessions).then(a.label.cmp(&b.label)));
    Ok(Triage {
        scope: if own.is_some() { "own" } else { "team" }.to_owned(),
        groups,
        topics,
        concept_proposals: Vec::new(),
        evaluation: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes_and_refs() {
        assert_eq!(prefix("feat/42-export").as_deref(), Some("feat"));
        assert_eq!(prefix("fix-invoice-3").as_deref(), Some("fix-invoice"));
        assert_eq!(prefix("42-x"), None);
        let mut r = BTreeSet::new();
        for t in [
            "feat/42-export",
            "issue-7",
            "GH-9",
            "wip-11",
            "fixes #12 now",
            "13-x",
            "v2",
        ] {
            refs_into(t, &mut r);
        }
        assert_eq!(r.into_iter().collect::<Vec<_>>(), [7, 9, 11, 12, 13, 42]);
        let repo = "repo:github.com/acme/billing";
        assert_eq!(
            branch_card(repo, "feat/42-export").as_deref(),
            Some("card:github.com/acme/billing#42")
        );
        assert_eq!(branch_card(repo, "main"), None);
        assert_eq!(
            branch_card(repo, "feat/42-then-43"),
            None,
            "two numbers: none"
        );
        assert_eq!(branch_card("repo:local/0123456789abcdef", "fix-3"), None);
    }
}
