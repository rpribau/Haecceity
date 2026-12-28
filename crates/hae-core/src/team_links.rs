//! What connects people, cards and repositories in the team store (T97-002, T97-003): the edges no
//! single record states, worked out from the records and the mirrored cards after every sync and
//! every write. docs/TEAM.md "What a link is" has the rule. Everything read here is already in the
//! team store (the forge's cards, the records people published), and nothing of it leaves the
//! machine.
//!
//! **The edges** (`source` and `extra.by` `links`; found again and replaced by their `packet`):
//! - per card, `packet` `links:<card key>`: `Person works_on Card` (assigned, or a session of
//!   theirs is linked to it) and `Card references|closes Card` (its title or text names the other,
//!   and the team store has the other). What a pull request says that is a chip on its issue
//!   (T96-003) is said of the issue (T101-002);
//! - per repository, `packet` `links:<repo key>`: `Repository references Repository` (cards of the
//!   one name cards of the other, or a session in the one is linked to a card of the other);
//! - per person, `packet` `links:<person key>`: `Person works_on Repository` when a card of it is
//!   assigned to them and no published record says it already (T101-005);
//! - per directive, `packet` `links:<directive key>`: `Directive references Card|Repository` its
//!   title or text names (T101-005);
//! - per card, directive, file, symbol and session, `packet` `links:<its key>`: `about Concept`
//!   when its own words, but no repository's or card's name in them, name an active concept by its
//!   label or an alias; `extra.why` says which words, and whose alias (T101-001, T107-004). A record is not changed and nothing is published;
//! - per published session, `packet` the session's own, so they expire with it: `Person authored
//!   Session|Decision|Problem|Fact` and `Person touches File`.
//!
//! **What `open` leaves out** (`extra.hidden`, [`hae_knowledge::query::HIDDEN`]): a pin and a link
//! that were taken back, the proposals of a session whose card was decided (T101-004), and the
//! card of a pull request that is a chip on its issue, on the repository's list (T101-002).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use hae_forge::RepoSlug;
use hae_knowledge::query::HIDDEN;
use hae_knowledge::{
    Batch, Evidence, MeLink, MeView, NewEdge, Node, NodeKind, Origin, Relation, Store, Trust,
};
use hae_team::kanban::{neighbours, nodes_of};
use hae_team::views::MapLink;
use serde_json::{Value, json};

use crate::team_names::{Concepts, Repositories};

/// `extra.references` of a mirrored card: `[{"card": "card:<repo id>#<n>", "closes": bool}]`.
pub const REFERENCES: &str = "references";

/// One edge wanted: `(from key, to key, relation)` and its `extra`.
type Wanted = BTreeMap<(String, String, Relation), Value>;

/// The card key of a reference.
pub fn card_key(r: &hae_forge::Reference) -> String {
    let id = r.repository.strip_prefix("repo:").unwrap_or(&r.repository);
    format!("card:{id}#{}", r.number)
}

/// The cards `card` names, with whether it closes them: what the forge's adapter read from the
/// whole text, else (a card of the team repository, or one mirrored before T97) the text the
/// store keeps.
fn references(card: &Node, repository: Option<&str>) -> Vec<(String, bool)> {
    if let Some(list) = card.extra.get(REFERENCES).and_then(Value::as_array) {
        return (list.iter())
            .filter_map(|r| Some((r["card"].as_str()?.to_owned(), r["closes"] == true)))
            .collect();
    }
    let Some(slug) = repository.and_then(RepoSlug::parse) else {
        return Vec::new();
    };
    hae_forge::github::references(&format!("{}\n{}", card.label, card.text), &slug)
        .iter()
        .map(|r| (card_key(r), r.closes))
        .collect()
}

/// Bring the store's derived edges to what its records and cards say now. Only what changed is
/// written, so a second pass writes nothing.
pub fn connect(store: &dyn Store, now: u64) -> hae_team::Result<()> {
    let nodes = nodes_of(
        store,
        &[
            NodeKind::Card,
            NodeKind::Person,
            NodeKind::Session,
            NodeKind::Repository,
            NodeKind::Directive,
            NodeKind::Concept,
            NodeKind::File,
            NodeKind::Symbol,
        ],
    )?;
    let of = |kind: NodeKind| nodes.iter().filter(move |n| n.kind == kind);
    // A forge ignores the case of an owner, a repository and a login.
    let keys: HashMap<String, &Node> = (nodes.iter())
        .map(|n| (n.key.to_ascii_lowercase(), n))
        .collect();
    let find = |key: &str| keys.get(&key.to_ascii_lowercase()).copied();
    let person = |account: &str| {
        find(&hae_team::build::person_key(account)).filter(|n| n.kind == NodeKind::Person)
    };
    let concepts = Concepts::of(of(NodeKind::Concept));
    let repositories = Repositories::of(of(NodeKind::Repository).map(|n| n.key.as_str()));
    // (one repository, another) → the cards that connect them
    let mut repos: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    let mut join = |a: Option<&str>, b: Option<&str>, by: &str| {
        if let (Some(a), Some(b)) = (a, b)
            && !a.eq_ignore_ascii_case(b)
        {
            (repos.entry((a.to_owned(), b.to_owned())).or_default()).insert(by.to_owned());
        }
    };
    let mut batch = Batch::default();
    // The derived edges by the node that holds them.
    let mut wanted: BTreeMap<String, Wanted> = BTreeMap::new();
    let mut want = |of: &str, from: &str, to: &str, relation: Relation, extra: Value| {
        (wanted.entry(of.to_owned()).or_default())
            .entry((from.to_owned(), to.to_owned(), relation))
            .or_insert(extra);
    };
    // The pull requests that are a chip on an issue → that issue (T101-002).
    let mut chips: HashMap<i64, Node> = HashMap::new();
    for card in of(NodeKind::Card) {
        if let Some(issue) = hae_team::kanban::closes(store, card)? {
            chips.insert(card.id, issue);
        }
    }
    // (person, repository) → how many of its cards are assigned to them
    let mut assigned: BTreeMap<(String, String), u64> = BTreeMap::new();
    // session → the concepts its cards name, with the card
    let mut by_card: HashMap<i64, BTreeMap<String, String>> = HashMap::new();

    for card in of(NodeKind::Card) {
        let own = hae_team::kanban::card_repository(card);
        let shown = chips.get(&card.id).unwrap_or(card);
        let host = own.as_deref().and_then(RepoSlug::parse).map(|s| s.host);
        for a in (card.extra.get("assignees").and_then(Value::as_array))
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            let account = match (a.contains('/'), &host) {
                (true, _) => a.to_owned(),
                (false, Some(host)) => format!("acct:{host}/{a}"),
                (false, None) => continue,
            };
            if let Some(p) = person(&account) {
                want(
                    &shown.key,
                    &p.key,
                    &shown.key,
                    Relation::WorksOn,
                    json!({"by": "links", "how": "assigned"}),
                );
                if shown.id == card.id
                    && let Some(repo) = own.as_deref().and_then(find)
                {
                    *(assigned.entry((p.key.clone(), repo.key.clone()))).or_default() += 1;
                }
            }
        }
        let named = named_by(
            (&concepts, &repositories),
            [("title", &*card.label), ("text", &*card.text)],
        );
        let whose = match shown.id == card.id {
            true => "its".to_owned(),
            false => format!("{}'s", short(&card.key)),
        };
        for (concept, says) in &named {
            let why = format!("{whose} {says}");
            want(
                &shown.key,
                &shown.key,
                concept,
                Relation::About,
                because(&why),
            );
        }
        for (e, session) in neighbours(store, card, Relation::Links, false)? {
            if session.kind != NodeKind::Session || !e.counts() {
                continue;
            }
            if let Some(p) = session.author.as_deref().and_then(person) {
                want(
                    &shown.key,
                    &p.key,
                    &shown.key,
                    Relation::WorksOn,
                    json!({"by": "links", "how": "session"}),
                );
            }
            let at = session.extra.get("repository").and_then(Value::as_str);
            join(at, own.as_deref(), &shown.key);
            for (concept, says) in &named {
                (by_card
                    .entry(session.id)
                    .or_default()
                    .entry(concept.clone()))
                .or_insert_with(|| format!("{}'s {says}", short(&card.key)));
            }
        }
        let is_pull = card.extra.get("is_pull").and_then(Value::as_bool) == Some(true);
        for (key, closes) in references(card, own.as_deref()) {
            let Some(other) = find(&key).filter(|n| n.kind == NodeKind::Card) else {
                continue;
            };
            let other = chips.get(&other.id).unwrap_or(other);
            if other.id == shown.id {
                // Its own page says which issue it closes; the issue lists the pull request.
                if other.id != card.id {
                    let extra = json!({"by": "links", HIDDEN: card.key});
                    let closes = Relation::Closes;
                    want(&card.key, &card.key, &other.key, closes, extra);
                }
                continue;
            }
            let relation = match closes && is_pull {
                true => Relation::Closes,
                false => Relation::References,
            };
            want(
                &shown.key,
                &shown.key,
                &other.key,
                relation,
                json!({"by": "links"}),
            );
            let theirs = hae_team::kanban::card_repository(other);
            join(own.as_deref(), theirs.as_deref(), &shown.key);
        }
        hide(store, card, chips.contains_key(&card.id), &mut batch)?;
    }

    for ((from, to), cards) in repos {
        want(
            &from,
            &from,
            &to,
            Relation::References,
            json!({"by": "links", "count": cards.len(),
                   "cards": cards.into_iter().take(8).collect::<Vec<_>>()}),
        );
    }

    for d in of(NodeKind::Directive) {
        for (concept, says) in named_by(
            (&concepts, &repositories),
            [("title", &*d.label), ("text", &*d.text)],
        ) {
            let why = because(&format!("its {says}"));
            want(&d.key, &d.key, &concept, Relation::About, why);
        }
        let stated: BTreeSet<i64> = (neighbours(store, d, Relation::AppliesTo, true)?.into_iter())
            .map(|(_, n)| n.id)
            .collect();
        for (key, name) in repositories.named_in(&format!("{}\n{}", d.label, d.text)) {
            let Some(to) = find(&key).filter(|n| !stated.contains(&n.id)) else {
                continue;
            };
            let to = chips.get(&to.id).unwrap_or(to);
            let why = because(&format!("its text names {name}"));
            want(&d.key, &d.key, &to.key, Relation::References, why);
        }
    }

    // A file and a symbol are kept in the store after their record was withdrawn: only what a
    // standing record touched is joined to a concept, so that no one finds the rest through it.
    let mut read: BTreeSet<i64> = BTreeSet::new();
    for s in of(NodeKind::Session) {
        let mut about: BTreeMap<String, String> = BTreeMap::new();
        let own = named_by((&concepts, &repositories), [("title", s.label.as_str())]);
        for (concept, says) in own {
            about.insert(concept, format!("its {says}"));
        }
        for (concept, why) in by_card.remove(&s.id).unwrap_or_default() {
            about.entry(concept).or_insert(why);
        }
        for (_, f) in neighbours(store, s, Relation::Touches, true)? {
            if f.kind != NodeKind::File {
                continue;
            }
            // `money.py`, `money_test.go`: the name without its ending
            let stem = f.label.split('.').find(|p| !p.is_empty()).unwrap_or("");
            for (concept, name) in concepts.named_in(stem) {
                let why = format!("it changed {}, named {name}", f.label);
                about.entry(concept.clone()).or_insert(why);
                let why = because(&format!("its name says {name}"));
                want(&f.key, &f.key, &concept, Relation::About, why);
            }
            if !read.insert(f.id) {
                continue;
            }
            for (_, sym) in neighbours(store, &f, Relation::Defines, true)? {
                for (concept, name) in concepts.named_in(&sym.label) {
                    let why = because(&format!("its name says {name}"));
                    want(&sym.key, &sym.key, &concept, Relation::About, why);
                }
            }
        }
        // What the record itself says it is about is not said twice.
        let stated: BTreeSet<String> = (neighbours(store, s, Relation::About, true)?.into_iter())
            .filter(|(e, _)| e.packet != Some(handle(&s.key)))
            .map(|(_, n)| n.key)
            .collect();
        for (concept, why) in about {
            if !stated.contains(&concept) {
                want(&s.key, &s.key, &concept, Relation::About, because(&why));
            }
        }
    }

    for ((p, repo), cards) in assigned {
        let (Some(from), Some(to)) = (find(&p), find(&repo)) else {
            continue;
        };
        let published = (store.edges_of(from.id)?.iter()).any(|e| {
            let here = e.dst == to.id && e.relation == Relation::WorksOn;
            here && e.valid_to.is_none() && e.extra.get("packets").is_some()
        });
        if !published {
            let extra = json!({"by": "links", "how": "assigned", "cards": cards});
            want(&p, &p, &repo, Relation::WorksOn, extra);
        }
    }

    for n in &nodes {
        let want = wanted.remove(&n.key).unwrap_or_default();
        replace(store, n, want, &mut batch, now)?;
    }

    // What each person already has, once per person.
    let mut has: HashMap<i64, BTreeSet<(i64, Relation, Option<String>)>> = HashMap::new();
    for s in of(NodeKind::Session) {
        let (Some(p), Some(packet)) = (s.author.as_deref().and_then(person), &s.packet) else {
            continue;
        };
        if let std::collections::hash_map::Entry::Vacant(e) = has.entry(p.id) {
            e.insert(
                (store.edges_of(p.id)?.into_iter())
                    .filter(|e| e.valid_to.is_none())
                    .map(|e| (e.dst, e.relation, e.packet))
                    .collect(),
            );
        }
        let mut made = vec![(s.clone(), Relation::Authored)];
        for (_, n) in neighbours(store, s, Relation::Touches, true)? {
            if n.kind == NodeKind::File {
                made.push((n, Relation::Touches));
            }
        }
        for (_, n) in neighbours(store, s, Relation::Supports, false)? {
            let said = matches!(
                n.kind,
                NodeKind::Decision | NodeKind::Problem | NodeKind::Fact
            );
            if said && n.author == s.author {
                made.push((n, Relation::Authored));
            }
        }
        for (n, relation) in made {
            if has[&p.id].contains(&(n.id, relation, Some(packet.clone()))) {
                continue;
            }
            let mut e = edge(
                &p.key,
                &n.key,
                relation,
                json!({"by": "links"}),
                s.valid_from,
            );
            e.packet = Some(packet.clone());
            e.evidence.session = Some(packet.clone());
            batch.edges.push(e);
        }
    }
    if !batch.edges.is_empty() {
        store.apply(batch, now)?;
    }
    Ok(())
}

/// The commits of published records by their subject, not their id, where a folder of their
/// repository is on this machine (T101-006). A record holds only the ids: the subject is read
/// here, from the person's own maps, and is not published.
pub fn name_commits(
    store: &dyn Store,
    data_dir: &std::path::Path,
    now: u64,
) -> hae_team::Result<()> {
    let mut unnamed: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut nodes: HashMap<String, Node> = HashMap::new();
    for c in nodes_of(store, &[NodeKind::Commit])? {
        let Some(sha) = c
            .key
            .strip_prefix("commit:")
            .filter(|s| s.starts_with(&c.label))
        else {
            continue;
        };
        let sha = sha.to_owned();
        for (_, repo) in neighbours(store, &c, Relation::InRepository, true)? {
            unnamed.entry(repo.key).or_default().insert(sha.clone());
        }
        nodes.insert(sha, c);
    }
    let mut batch = Batch::default();
    for (repo, shas) in unnamed {
        for (sha, subject) in hae_knowledge::registry::commit_subjects(data_dir, &repo, &shas) {
            if let Some(mut c) = nodes.remove(&sha) {
                c.label = hae_protocol::text::hide_credentials(&subject);
                batch.nodes.push(hae_team::build::again(c));
            }
        }
    }
    if !batch.nodes.is_empty() {
        store.apply(batch, now)?;
    }
    Ok(())
}

/// The concepts the parts of a thing name → which part, by which name: `title says "Money"`.
fn named_by<'a>(
    (concepts, repositories): (&Concepts, &Repositories),
    parts: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for (part, text) in parts {
        for (concept, name) in concepts.named_in(&repositories.taken_out_of(text)) {
            out.entry(concept)
                .or_insert_with(|| format!("{part} says {name}"));
        }
    }
    out
}

/// The `extra` of an edge that rests on `why`.
fn because(why: &str) -> Value {
    json!({"by": "links", "why": why})
}

/// `card:<host>/<owner>/<name>#5` as people write it: `name#5`.
fn short(card: &str) -> &str {
    card.rsplit('/').next().unwrap_or(card)
}

/// Mark on the edges into `card` what `open` leaves out (T101-002, T101-004): only an edge whose
/// mark changed is written. `chip`: it is a pull request shown on its issue.
fn hide(store: &dyn Store, card: &Node, chip: bool, batch: &mut Batch) -> hae_team::Result<()> {
    let pins: BTreeSet<String> = (hae_team::kanban::pins(store, &card.key)?.into_iter())
        .map(|(_, who)| who)
        .collect();
    for e in store.edges_of(card.id)? {
        if e.valid_to.is_some() {
            continue;
        }
        let (Some(src), Some(dst)) = (store.node_by_id(e.src)?, store.node_by_id(e.dst)?) else {
            continue;
        };
        let mark = match (e.relation, src.kind) {
            (Relation::Pinned, _) if dst.id == card.id => {
                let who = e.author.as_ref().unwrap_or(&src.key);
                (!pins.contains(who)).then_some(Value::Bool(true))
            }
            (Relation::Links, NodeKind::PullRequest) if chip && dst.id == card.id => {
                Some(Value::String(card.key.clone()))
            }
            (Relation::Links, _) if dst.id == card.id => {
                let gone = match e.trust {
                    Trust::Proposed => hae_team::kanban::decided(store, &src)?,
                    _ => !e.counts(),
                };
                gone.then_some(Value::Bool(true))
            }
            (Relation::InRepository, _) if chip && src.id == card.id => {
                Some(Value::String(card.key.clone()))
            }
            (Relation::InRepository, _) if src.id == card.id => None,
            _ => continue,
        };
        if e.extra.get(HIDDEN) == mark.as_ref() {
            continue;
        }
        let mut extra = match e.extra {
            Value::Object(extra) => extra,
            _ => Default::default(),
        };
        match mark {
            Some(mark) => extra.insert(HIDDEN.into(), mark),
            None => extra.remove(HIDDEN),
        };
        batch.edges.push(NewEdge {
            src_key: src.key,
            dst_key: dst.key,
            relation: e.relation,
            origin: e.origin,
            source: extra
                .get("by")
                .and_then(Value::as_str)
                .unwrap_or("team")
                .into(),
            confidence: e.confidence,
            evidence: e.evidence,
            valid_from: e.valid_from,
            trust: e.trust,
            author: e.author,
            packet: e.packet,
            extra: Value::Object(extra),
        });
    }
    Ok(())
}

/// What the derived edges of the node `key` carry as `packet`, to be found again.
fn handle(key: &str) -> String {
    format!("links:{key}")
}

/// `want` in place of the derived edges `of` holds: nothing when they are the same.
fn replace(
    store: &dyn Store,
    of: &Node,
    want: Wanted,
    batch: &mut Batch,
    now: u64,
) -> hae_team::Result<()> {
    let handle = handle(&of.key);
    let mut have = Wanted::new();
    for e in store.edges_of(of.id)? {
        if e.valid_to.is_none()
            && e.packet.as_deref() == Some(&handle)
            && let (Some(from), Some(to)) = (store.node_by_id(e.src)?, store.node_by_id(e.dst)?)
        {
            have.insert((from.key, to.key, e.relation), e.extra);
        }
    }
    if have == want {
        return Ok(());
    }
    if !have.is_empty() {
        store.expire_packet(&handle, now)?;
    }
    for ((from, to, relation), extra) in want {
        let mut e = edge(&from, &to, relation, extra, now);
        e.packet = Some(handle.clone());
        batch.edges.push(e);
    }
    Ok(())
}

fn edge(src: &str, dst: &str, relation: Relation, extra: Value, at: u64) -> NewEdge {
    NewEdge {
        src_key: src.to_owned(),
        dst_key: dst.to_owned(),
        relation,
        origin: Origin::Det,
        source: "links".into(),
        confidence: 1.0,
        evidence: Evidence::default(),
        valid_from: at,
        trust: Trust::Structural,
        author: None,
        packet: None,
        extra,
    }
}

/// What the team's cards say about the person's own repositories, into `/knowledge me`: one whose
/// cards name another's cards `mentions` it (T97-002). It is said on this machine only.
pub fn add_to_me(store: &dyn Store, view: &mut MeView) {
    let mut found = Vec::new();
    for x in &view.repositories {
        let Some(repo) = store.node(&x.key).ok().flatten().filter(Node::live) else {
            continue;
        };
        for (e, to) in neighbours(store, &repo, Relation::References, true).unwrap_or_default() {
            let cards: Vec<&str> = (e.extra["cards"].as_array().into_iter().flatten())
                .filter_map(Value::as_str)
                .map(|c| {
                    let id = c.strip_prefix("card:").unwrap_or(c);
                    id.split_once('/').map_or(id, |(_, path)| path)
                })
                .collect();
            if view.repositories.iter().any(|y| y.key == to.key) {
                found.push(MeLink {
                    from: x.key.clone(),
                    to: to.key,
                    why: "mentions".into(),
                    label: cards[..cards.len().min(3)].join(", "),
                    count: e.extra["count"].as_u64().unwrap_or(1),
                });
            }
        }
    }
    for l in found {
        let same = |m: &&mut MeLink| m.why == l.why && m.from == l.from && m.to == l.to;
        match view.links.iter_mut().find(same) {
            Some(m) => {
                let names: Vec<&str> = m.label.split(", ").chain(l.label.split(", ")).collect();
                let label = names[..names.len().min(3)].join(", ");
                m.count += l.count;
                m.label = label;
            }
            None => view.links.push(l),
        }
    }
}

/// The links between the members of the team map (`TeamStatus.links`, T97-003): people,
/// repositories, cards, concepts and directives. A concept meets a card by its words and a
/// repository by its cards' words, and all of them, and a person, through the sessions about it.
pub fn map_links(store: &dyn Store) -> hae_team::Result<Vec<MapLink>> {
    let mut out: BTreeMap<(String, String, Relation), u64> = BTreeMap::new();
    for n in nodes_of(
        store,
        &[
            NodeKind::Person,
            NodeKind::Repository,
            NodeKind::Card,
            NodeKind::Directive,
            NodeKind::Session,
        ],
    )? {
        let live = store.edges_of(n.id)?;
        let live = live
            .iter()
            .filter(|e| e.valid_to.is_none() && e.src == n.id && e.extra.get(HIDDEN).is_none());
        let mut concepts = Vec::new();
        let mut about = vec![];
        for e in live {
            let Some(to) = store.node_by_id(e.dst)?.filter(Node::live) else {
                continue;
            };
            let count = |k: &str| e.extra.get(k).and_then(Value::as_u64).unwrap_or(1).max(1);
            match (n.kind, e.relation, to.kind) {
                (NodeKind::Session | NodeKind::Card, Relation::About, NodeKind::Concept) => {
                    concepts.push(to.key);
                }
                (NodeKind::Session, Relation::WorksOn, NodeKind::Repository)
                | (NodeKind::Card, Relation::InRepository, NodeKind::Repository) => {
                    about.push(to.key);
                }
                (NodeKind::Session, Relation::Links, NodeKind::Card) if e.counts() => {
                    let shown = hae_team::kanban::closes(store, &to)?.unwrap_or(to);
                    about.push(shown.key);
                }
                (NodeKind::Person, Relation::WorksOn, NodeKind::Repository) => {
                    out.insert((n.key.clone(), to.key, e.relation), count("packets"));
                }
                (NodeKind::Repository, Relation::References, NodeKind::Repository) => {
                    out.insert((n.key.clone(), to.key, e.relation), count("count"));
                }
                (NodeKind::Person, Relation::WorksOn, NodeKind::Card)
                | (NodeKind::Card, Relation::References | Relation::Closes, NodeKind::Card)
                | (
                    NodeKind::Directive,
                    _,
                    NodeKind::Repository | NodeKind::Concept | NodeKind::Card,
                ) => {
                    out.insert((n.key.clone(), to.key, e.relation), 1);
                }
                _ => {}
            }
        }
        if n.kind == NodeKind::Card && !concepts.is_empty() {
            about.push(n.key.clone());
        }
        if matches!(n.kind, NodeKind::Session | NodeKind::Card) {
            about.extend(n.author.as_deref().map(hae_team::build::person_key));
            for c in &concepts {
                for a in &about {
                    *(out.entry((a.clone(), c.clone(), Relation::About))).or_default() += 1;
                }
            }
        }
    }
    Ok(out
        .into_iter()
        .map(|((from, to, relation), count)| MapLink {
            from,
            to,
            relation,
            count,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use hae_knowledge::{MemStore, NewNode};

    const BOB: &str = "acct:git.lab/bob";

    fn node(key: &str, kind: NodeKind, extra: Value) -> NewNode {
        NewNode {
            key: key.into(),
            kind,
            label: key.into(),
            text: String::new(),
            origin: Origin::Det,
            source: "team".into(),
            confidence: 1.0,
            evidence: Evidence::default(),
            valid_from: 1,
            extra,
            trust: Trust::Structural,
            author: None,
            packet: None,
        }
    }

    fn links(store: &dyn Store) -> Vec<String> {
        (map_links(store).unwrap().iter())
            .map(|l| {
                let id = |k: &str| k.replace("git.lab/", "");
                format!(
                    "{} {} {} {}",
                    id(&l.from),
                    l.relation.as_str(),
                    id(&l.to),
                    l.count
                )
            })
            .collect()
    }

    /// Two repositories: an issue of `orders` names one of `contracts` and is assigned to bob, a
    /// pull request closes it, and bob's published session in `orders`, about a concept, touched
    /// a file and is linked to the card of `contracts`.
    fn store() -> MemStore {
        let store = MemStore::new();
        let mut b = Batch::default();
        b.nodes.push(node("team:t", NodeKind::Team, json!({})));
        for r in ["orders", "contracts"] {
            b.edges.push(edge(
                &format!("repo:git.lab/hae/{r}"),
                "team:t",
                Relation::MemberOf,
                json!({}),
                1,
            ));
            b.nodes.push(node(
                &format!("repo:git.lab/hae/{r}"),
                NodeKind::Repository,
                json!({}),
            ));
        }
        let card =
            |k: &str, extra: Value| node(&format!("card:git.lab/hae/{k}"), NodeKind::Card, extra);
        b.nodes.push(card("contracts#1", json!({"references": []})));
        b.nodes.push(card(
            "orders#2",
            json!({"assignees": ["Bob", "nobody"], "references": [
                {"card": "card:git.lab/hae/Contracts#1", "closes": true},
                {"card": "card:git.lab/hae/contracts#99", "closes": false}]}),
        ));
        b.nodes.push(card(
            "orders#3",
            json!({"is_pull": true, "references": [
                {"card": "card:git.lab/hae/orders#2", "closes": true}]}),
        ));
        // mirrored before the references were read from the whole text
        let mut old = card("orders#4", json!({}));
        old.text = "Builds on #2.".into();
        b.nodes.push(old);
        b.nodes
            .push(node("person:git.lab/bob", NodeKind::Person, json!({})));
        b.nodes
            .push(node("concept:money", NodeKind::Concept, json!({})));
        let mut s = node(
            "ses:s:1",
            NodeKind::Session,
            json!({"repository": "repo:git.lab/hae/orders"}),
        );
        let mut d = node("decision:p1/0", NodeKind::Decision, json!({}));
        for n in [&mut s, &mut d] {
            n.author = Some(BOB.into());
            n.packet = Some("p1".into());
        }
        b.nodes.extend([
            s,
            d,
            node("file:git.lab/hae/orders:a.py", NodeKind::File, json!({})),
        ]);
        for (from, to, r) in [
            ("ses:s:1", "repo:git.lab/hae/orders", Relation::WorksOn),
            ("ses:s:1", "concept:money", Relation::About),
            ("ses:s:1", "card:git.lab/hae/contracts#1", Relation::Links),
            ("ses:s:1", "file:git.lab/hae/orders:a.py", Relation::Touches),
            ("decision:p1/0", "ses:s:1", Relation::Supports),
        ] {
            let mut e = edge(from, to, r, json!({}), 1);
            e.packet = Some("p1".into());
            b.edges.push(e);
        }
        for k in ["contracts#1", "orders#2", "orders#3", "orders#4"] {
            let repo = k.split('#').next().unwrap();
            b.edges.push(edge(
                &format!("card:git.lab/hae/{k}"),
                &format!("repo:git.lab/hae/{repo}"),
                Relation::InRepository,
                json!({}),
                1,
            ));
        }
        b.edges.push(edge(
            "person:git.lab/bob",
            "repo:git.lab/hae/orders",
            Relation::WorksOn,
            json!({"packets": 3}),
            1,
        ));
        store.apply(b, 1).unwrap();
        store
    }

    #[test]
    fn t97_002_cards_people_and_repositories_are_linked() {
        let store = store();
        connect(&store, 2).unwrap();
        assert_eq!(
            links(&store),
            [
                "card:hae/contracts#1 about concept:money 1",
                "card:hae/orders#2 references card:hae/contracts#1 1",
                "card:hae/orders#3 closes card:hae/orders#2 1",
                "card:hae/orders#4 references card:hae/orders#2 1",
                "person:bob works_on card:hae/contracts#1 1",
                "person:bob works_on card:hae/orders#2 1",
                "person:bob about concept:money 1",
                "person:bob works_on repo:hae/orders 3",
                "repo:hae/orders about concept:money 1",
                "repo:hae/orders references repo:hae/contracts 2",
            ],
            "an issue closes nothing, and a card the team does not have gets no link"
        );
        let bob = store.node("person:git.lab/bob").unwrap().unwrap();
        let of = |r| -> Vec<String> {
            (neighbours(&store, &bob, r, true).unwrap().into_iter())
                .map(|(_, n)| n.key)
                .collect()
        };
        assert_eq!(of(Relation::Touches), ["file:git.lab/hae/orders:a.py"]);
        assert_eq!(of(Relation::Authored), ["ses:s:1", "decision:p1/0"]);
    }

    #[test]
    fn t97_002_a_second_pass_writes_nothing_and_a_change_takes_its_links_away() {
        let store = store();
        connect(&store, 2).unwrap();
        let edges = store.stats().unwrap().edges;
        connect(&store, 3).unwrap();
        assert_eq!(store.stats().unwrap().edges, edges);
        // the issue no longer names the other card nor its assignee; the record is withdrawn
        let card = node(
            "card:git.lab/hae/orders#2",
            NodeKind::Card,
            json!({"assignees": [], "references": []}),
        );
        let b = Batch {
            nodes: vec![card],
            ..Batch::default()
        };
        store.apply(b, 4).unwrap();
        store.expire_packet("p1", 4).unwrap();
        connect(&store, 5).unwrap();
        assert_eq!(
            links(&store),
            [
                "card:hae/orders#3 closes card:hae/orders#2 1",
                "card:hae/orders#4 references card:hae/orders#2 1",
                "person:bob works_on repo:hae/orders 3",
            ]
        );
        let bob = store.node("person:git.lab/bob").unwrap().unwrap();
        for r in [Relation::Touches, Relation::Authored] {
            assert!(
                neighbours(&store, &bob, r, true).unwrap().is_empty(),
                "{r:?}"
            );
        }
    }

    /// What `open` of `key` lists: `<-about- card orders#2: its title says "Money"`.
    fn opened(store: &dyn Store, key: &str) -> Vec<String> {
        let q = hae_knowledge::Query::Open {
            name: key.into(),
            limit: None,
        };
        let hae_knowledge::Answer::Opened(o) = store.answer(&q, &Default::default()).unwrap()
        else {
            panic!("{key} does not open");
        };
        let mut out: Vec<String> = (o.groups.iter())
            .flat_map(|g| g.nodes.iter().map(move |n| (g, n)))
            .map(|(g, n)| {
                let arrow = if g.outgoing { "->" } else { "<-" };
                let why = n.why.as_ref().map_or(String::new(), |w| format!(": {w}"));
                let key = n.key.replace("git.lab/", "");
                format!("{arrow} {} {key}{why}", g.relation.as_str())
            })
            .collect();
        out.sort();
        out
    }

    fn named(key: &str, kind: NodeKind, label: &str, extra: Value) -> NewNode {
        let mut n = node(key, kind, extra);
        n.label = label.into();
        n
    }

    /// [`store`] with a vocabulary, words in the cards, two directives and symbols.
    fn worded() -> MemStore {
        let store = store();
        let mut b = Batch::default();
        let concept = |slug: &str, label: &str, extra| {
            named(&format!("concept:{slug}"), NodeKind::Concept, label, extra)
        };
        b.nodes.extend([
            concept(
                "money",
                "Money",
                json!({"status": "active", "aliases": ["Minor units"]}),
            ),
            concept(
                "error-code",
                "Error code",
                json!({"status": "active", "aliases": []}),
            ),
            concept(
                "refund",
                "Refund",
                json!({"status": "retired", "aliases": []}),
            ),
        ]);
        let mut card = named(
            "card:git.lab/hae/orders#4",
            NodeKind::Card,
            "Refund in minor units",
            json!({"references": []}),
        );
        card.text = "Answer with error codes.".into();
        let mut d = named(
            "directive:d1",
            NodeKind::Directive,
            "Money is whole numbers",
            json!({}),
        );
        d.text = "Change hae/contracts first, see contracts#1; orders follows.".into();
        b.nodes.extend([card, d]);
        let py = "git.lab/hae/orders:src/error_codes.py";
        b.nodes.extend([
            named(
                &format!("file:{py}"),
                NodeKind::File,
                "error_codes.py",
                json!({}),
            ),
            named(
                &format!("sym:{py}::parse_money"),
                NodeKind::Symbol,
                "parse_money",
                json!({}),
            ),
            named(
                &format!("sym:{py}::run"),
                NodeKind::Symbol,
                "run",
                json!({}),
            ),
        ]);
        let mut touched = edge(
            "ses:s:1",
            &format!("file:{py}"),
            Relation::Touches,
            json!({}),
            1,
        );
        touched.packet = Some("p1".into());
        b.edges.push(touched);
        for name in ["parse_money", "run"] {
            b.edges.push(edge(
                &format!("file:{py}"),
                &format!("sym:{py}::{name}"),
                Relation::Defines,
                json!({}),
                1,
            ));
        }
        b.edges.push(edge(
            "directive:d1",
            "repo:git.lab/hae/orders",
            Relation::AppliesTo,
            json!({}),
            1,
        ));
        store.apply(b, 1).unwrap();
        store
    }

    #[test]
    fn t101_001_a_concept_is_joined_to_what_names_it_and_says_why() {
        let store = worded();
        connect(&store, 2).unwrap();
        assert_eq!(
            opened(&store, "concept:money"),
            [
                r#"<- about card:hae/orders#4: its title says "Minor units", another name of Money"#,
                r#"<- about directive:d1: its title says "Money""#,
                "<- about ses:s:1",
                r#"<- about sym:hae/orders:src/error_codes.py::parse_money: its name says "Money""#,
            ]
        );
        assert_eq!(
            opened(&store, "concept:error-code"),
            [
                r#"<- about card:hae/orders#4: its text says "Error code""#,
                r#"<- about file:hae/orders:src/error_codes.py: its name says "Error code""#,
                r#"<- about ses:s:1: it changed error_codes.py, named "Error code""#,
            ]
        );
        assert!(opened(&store, "concept:refund").is_empty(), "retired");
        let links = links(&store);
        for line in [
            "card:hae/orders#4 about concept:money 1",
            "repo:hae/orders about concept:error-code 2",
            "directive:d1 about concept:money 1",
        ] {
            assert!(links.contains(&line.to_owned()), "{line}: {links:#?}");
        }
        let edges = store.stats().unwrap().edges;
        connect(&store, 3).unwrap();
        assert_eq!(store.stats().unwrap().edges, edges, "nothing to write");
        // The record is withdrawn: its session, files and symbols are not found through a concept.
        store.expire_packet("p1", 4).unwrap();
        connect(&store, 5).unwrap();
        assert_eq!(opened(&store, "concept:error-code").len(), 1);
        assert_eq!(opened(&store, "concept:money").len(), 2);
        assert!(
            nodes_of(&store, &[NodeKind::File, NodeKind::Symbol])
                .unwrap()
                .is_empty()
        );
    }

    /// T107-004: a repository's name and a card's reference are not the word they spell, and a
    /// word that is another name says whose.
    #[test]
    fn t107_004_a_repository_name_is_no_word_and_an_alias_is_said() {
        let store = worded();
        let mut b = Batch::default();
        b.nodes.push(named(
            "concept:price",
            NodeKind::Concept,
            "Price",
            json!({"status": "active", "aliases": ["Order"]}),
        ));
        for (id, title) in [
            ("d2", "Change hae/orders first, then orders#4"),
            ("d3", "Release what an order holds"),
        ] {
            let key = format!("directive:{id}");
            b.nodes
                .push(named(&key, NodeKind::Directive, title, json!({})));
        }
        store.apply(b, 1).unwrap();
        for d in ["directive:d2", "directive:d3"] {
            let mut b = Batch::default();
            b.edges.push(edge(
                d,
                "repo:git.lab/hae/orders",
                Relation::AppliesTo,
                json!({}),
                1,
            ));
            store.apply(b, 1).unwrap();
        }
        connect(&store, 2).unwrap();
        let price = opened(&store, "concept:price");
        assert!(
            price.contains(
                &r#"<- about directive:d3: its title says "Order", another name of Price"#
                    .to_owned()
            ),
            "{price:?}"
        );
        assert!(
            !price.iter().any(|l| l.contains("directive:d2")),
            "{price:?}"
        );
    }

    #[test]
    fn t101_005_a_directive_and_an_assignee_reach_cards_and_repositories() {
        let store = worded();
        let mut b = Batch::default();
        // bob is assigned a card of `contracts`, where he published nothing
        b.nodes.push(node(
            "card:git.lab/hae/contracts#1",
            NodeKind::Card,
            json!({"references": [], "assignees": ["bob"]}),
        ));
        store.apply(b, 1).unwrap();
        connect(&store, 2).unwrap();
        assert_eq!(
            opened(&store, "directive:d1"),
            [
                r#"-> about concept:money: its title says "Money""#,
                "-> applies_to repo:hae/orders",
                "-> references card:hae/contracts#1: its text names contracts#1",
                "-> references repo:hae/contracts: its text names hae/contracts",
            ]
        );
        let links = links(&store);
        for line in [
            "directive:d1 references card:hae/contracts#1 1",
            "directive:d1 references repo:hae/contracts 1",
            "person:bob works_on repo:hae/contracts 1",
            "person:bob works_on repo:hae/orders 3",
        ] {
            assert!(links.contains(&line.to_owned()), "{line}: {links:#?}");
        }
    }

    #[test]
    fn t101_002_a_pull_request_on_its_issue_is_not_a_second_card() {
        let store = store();
        let pr = "pr:git.lab/hae/orders#3";
        let mut b = Batch::default();
        b.nodes.extend([
            node(
                pr,
                NodeKind::PullRequest,
                json!({"number": 3, "merged": true}),
            ),
            node(
                "card:git.lab/hae/orders#2",
                NodeKind::Card,
                json!({"state": "closed"}),
            ),
            node(
                "card:git.lab/hae/orders#3",
                NodeKind::Card,
                json!({"is_pull": true, "merged": true, "assignees": ["bob"], "references": [
                    {"card": "card:git.lab/hae/orders#2", "closes": true},
                    {"card": "card:git.lab/hae/contracts#1", "closes": false}]}),
            ),
        ]);
        for to in ["card:git.lab/hae/orders#2", "card:git.lab/hae/orders#3"] {
            b.edges
                .push(edge(pr, to, Relation::Links, json!({"by": "forge"}), 1));
        }
        store.apply(b, 1).unwrap();
        connect(&store, 2).unwrap();
        let repo = opened(&store, "repo:git.lab/hae/orders");
        assert!(
            repo.contains(&"<- in_repository card:hae/orders#2".to_owned()),
            "{repo:#?}"
        );
        assert!(!repo.iter().any(|l| l.contains("orders#3")), "{repo:#?}");
        let issue = opened(&store, "card:git.lab/hae/orders#2");
        for line in [
            "<- links pr:hae/orders#3",
            "<- works_on person:bob",
            "-> references card:hae/contracts#1",
        ] {
            assert!(issue.contains(&line.to_owned()), "{line}: {issue:#?}");
        }
        assert!(!links(&store).iter().any(|l| l.contains("orders#3")));
        // its own page still says where it is
        let own = opened(&store, "card:git.lab/hae/orders#3");
        for line in [
            "-> in_repository repo:hae/orders",
            "-> closes card:hae/orders#2",
        ] {
            assert!(own.contains(&line.to_owned()), "{line}: {own:#?}");
        }
        assert!(
            !issue
                .iter()
                .any(|l| l.contains("orders#3 ") || l.contains("closes"))
        );
        let edges = store.stats().unwrap().edges;
        connect(&store, 3).unwrap();
        assert_eq!(store.stats().unwrap().edges, edges, "nothing to write");
    }

    #[test]
    fn t101_004_what_was_taken_back_is_not_listed() {
        let store = store();
        let card = "card:git.lab/hae/orders#2";
        let mut b = Batch::default();
        b.nodes.push(node(BOB, NodeKind::Account, json!({})));
        let mut other = node("ses:s:2", NodeKind::Session, json!({}));
        other.packet = Some("p2".into());
        b.nodes.push(other);
        let link = |from: &str, relation, trust, extra| {
            let mut e = edge(from, card, relation, extra, 1);
            e.trust = trust;
            e.origin = Origin::User;
            e
        };
        let pinned = |lane: Value| {
            let extra = json!({"lane": lane, "role": "member"});
            link(BOB, Relation::Pinned, Trust::Confirmed, extra)
        };
        b.edges.extend([
            pinned("next".into()),
            link(
                "ses:s:1",
                Relation::Links,
                Trust::Confirmed,
                json!({"by": "person"}),
            ),
            link(
                "ses:s:2",
                Relation::Links,
                Trust::Proposed,
                json!({"by": "model"}),
            ),
        ]);
        store.apply(b, 1).unwrap();
        connect(&store, 2).unwrap();
        let listed = |line: &str| opened(&store, card).iter().any(|l| l == line);
        let (pin, own, maybe) = (
            format!("<- pinned {}", BOB.replace("git.lab/", "")),
            "<- links ses:s:1",
            "<- links ses:s:2",
        );
        assert!(listed(&pin) && listed(own) && listed(maybe));

        let mut b = Batch::default();
        b.edges.extend([
            pinned(Value::Null),
            link(
                "ses:s:1",
                Relation::Links,
                Trust::Confirmed,
                json!({"by": "person", "unlinked": true}),
            ),
        ]);
        let mut none = node("ses:s:2", NodeKind::Session, json!({"no_card": true}));
        none.packet = Some("p2".into());
        b.nodes.push(none);
        store.apply(b, 3).unwrap();
        connect(&store, 4).unwrap();
        assert!(!listed(&pin) && !listed(own) && !listed(maybe));
        let lane = |now| hae_team::kanban::status(&store, card, 7, now).unwrap();
        assert_eq!(lane(5).by, "default", "an unlinked session moves no card");

        // said again
        let mut b = Batch::default();
        b.edges.push(pinned("next".into()));
        store.apply(b, 6).unwrap();
        connect(&store, 7).unwrap();
        assert!(listed(&pin) && !listed(own));
    }

    #[test]
    fn t101_006_a_commit_goes_by_its_subject_where_this_machine_knows_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("orders");
        std::fs::create_dir_all(&root).unwrap();
        let (known, other) = ("a".repeat(40), "b".repeat(40));
        let commit = |sha: &str, label: &str| {
            named(&format!("commit:{sha}"), NodeKind::Commit, label, json!({}))
        };
        // this machine's own map of a folder of `orders`
        let own = hae_knowledge::store_dir(dir.path(), &root);
        let own = hae_knowledge::SqliteStore::open(&own, &root, 1).unwrap();
        let nodes = vec![commit(&known, "Say what a refusal means")];
        let batch = Batch {
            nodes,
            ..Batch::default()
        };
        own.apply(batch, 1).unwrap();
        let mut row = hae_knowledge::registry::row(&root, false, 1, 1);
        row.repository = Some("repo:git.lab/hae/orders".into());
        hae_knowledge::registry::record(dir.path(), row, 1).unwrap();

        let store = store();
        let mut b = Batch::default();
        for sha in [&known, &other] {
            b.nodes.push(commit(sha, &sha[..12]));
            let to = "repo:git.lab/hae/orders";
            let from = format!("commit:{sha}");
            b.edges
                .push(edge(&from, to, Relation::InRepository, json!({}), 1));
        }
        store.apply(b, 1).unwrap();
        name_commits(&store, dir.path(), 2).unwrap();
        let label = |sha: &str| store.node(&format!("commit:{sha}")).unwrap().unwrap().label;
        assert_eq!(label(&known), "Say what a refusal means");
        assert_eq!(
            label(&other),
            other[..12],
            "a teammate's commit nobody fetched"
        );
    }
}
