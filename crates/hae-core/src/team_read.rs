//! What a person and their model get from the team's published work (T100; docs/TEAM.md "What a
//! teammate gets"). The project's store knows this machine's files, commits and chats; the team
//! store knows the work records of everyone and the forge's cards, under keys of its own. Every
//! way to ask (the `knowledge` tool, `/knowledge`, `hae knowledge`) goes through
//! [`TeamRead::answer`], which:
//! - takes a card by the name hae prints (`acme/billing#4`, `billing#4`, `#4`) and a published
//!   chat by its bare reference;
//! - takes a teammate's file, symbol or branch, a person, a concept and a repository by its bare
//!   name where the project has nothing of that name, and lists them in `find` (T107-002);
//! - joins the two: the reader's own file, symbol, commit, branch or card is found under the team's
//!   key, and the chats teammates published about it stand beside the reader's own;
//! - says of every card and pull request where it stands and how old that is
//!   ([`hae_team::kanban::state_line`]);
//! - marks a `links` member nobody confirmed, and puts it after the links that count.
//!
//! It copies nothing between the stores and writes nothing: what is said here was on this machine
//! already, and none of it leaves.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use hae_knowledge::query::{
    AMBIGUOUS_MAX, DEFAULT_LIMIT, MADE_LIMIT, MAX_LIMIT, MORE_LIMIT, MORE_MAX, RECENT_CHATS,
    RECORD_FILES, RECORDS_MAX, commit_key, for_model, label_folders, name_parts, path_keys, rows,
    terms,
};
use hae_knowledge::{
    Answer, CHANGE_KEY, Edge, Found, Group, How, Made, MadeCommit, MadeIn, Node, NodeKind, NodeRef,
    Opened, Query, Record, RecordFile, Relation, Store, unknown,
};
use hae_team::kanban::{closes, neighbours, nodes_of};

use crate::team::{TeamStore, team_answer, to_team};

/// The key prefix of a published chat (`hae_team::packet::session_ref`).
const PUBLISHED: &str = "ses:s:";

/// The team store as a reader of knowledge in one project sees it.
pub struct TeamRead {
    store: Arc<dyn Store>,
    /// `TeamPaths::hash`: what this machine's published chats are named with.
    hash: String,
    stalled_days: u32,
    root: PathBuf,
    /// `repo:<id>` of the project, read from git once, when first asked.
    repository: OnceLock<Option<String>>,
}

/// An answer, and where it is from.
pub struct Read {
    pub answer: Answer,
    /// The team store answered: the rows' ids and keys are its.
    pub from_team: bool,
    /// Some rows of a `find` are the team store's.
    pub joined: bool,
}

impl Read {
    /// Whether a teammate wrote some of it: a model gets it under the team's frame.
    pub fn holds_team(&self) -> bool {
        self.from_team || self.joined || rows(&self.answer).iter().any(|n| n.team.by.is_some())
    }

    /// The text for a model.
    pub fn for_model(&self, max_chars: usize) -> String {
        match self.holds_team() {
            true => crate::team::framed(&self.answer, max_chars),
            false => for_model(&self.answer, max_chars),
        }
    }
}

impl TeamRead {
    pub fn new(team: &dyn TeamStore, stalled_days: u32, root: &Path) -> Self {
        Self {
            store: team.store(),
            hash: team.paths().hash,
            stalled_days,
            root: root.to_owned(),
            repository: OnceLock::new(),
        }
    }

    pub fn store(&self) -> &Arc<dyn Store> {
        &self.store
    }

    /// The project's `<host>/<owner>/<name>`.
    fn repo_id(&self) -> Option<&str> {
        self.repository
            .get_or_init(|| hae_knowledge::extract::git::identity(&self.root).map(|i| i.repository))
            .as_deref()
            .and_then(|r| r.strip_prefix("repo:"))
    }

    /// `query` answered by the store that has it, with what the team knows joined in. `own`
    /// answers for the project; `of_team`: the team's pages ask the team store by name.
    pub fn answer(
        &self,
        query: &Query,
        project: Option<&dyn Store>,
        of_team: bool,
        own: &dyn Fn(&Query) -> Result<Answer, String>,
    ) -> Result<Read, String> {
        let err = |e: hae_team::TeamError| e.to_string();
        let team = &*self.store;
        let query = match self.named(query).map_err(err)? {
            Ok(query) => query,
            Err(answer) => return self.finish(answer, true, None, None).map_err(err),
        };
        if let (
            Query::Find {
                text, limit, scope, ..
            },
            false,
        ) = (&query, of_team)
            && scope.is_project()
        {
            let mut answer = own(&query)?;
            let joined = match &mut answer {
                Answer::Found(found) => {
                    let theirs = team_answer(team, &query)?;
                    let limit = limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
                    self.find(found, theirs, text, limit as usize, project)
                        .map_err(err)?
                }
                _ => false,
            };
            let mut read = self.finish(answer, false, project, None).map_err(err)?;
            read.joined = joined;
            return Ok(read);
        }
        // A `made` that will be joined needs every chat of this machine, to know which of the
        // team's are the same ones.
        let (asked, limit) = match &query {
            Query::Made { name, limit } => (made_of(name), limit.unwrap_or(MADE_LIMIT)),
            q => (q.clone(), RECENT_CHATS),
        };
        let mut from_team = of_team || to_team(&asked, team, project);
        let mut answer = match from_team {
            true => team_answer(team, &asked),
            false => own(&asked),
        };
        // The project's own first, when it has what the name says and not only like words.
        if !from_team
            && !matches!(&answer, Ok(a) if is_named(a, &asked, own))
            && let Some(theirs) = self.elsewhere(&asked).map_err(err)?
        {
            (answer, from_team) = (Ok(theirs), true);
        }
        let mut answer = answer?;
        if let Answer::Recent(r) = &mut answer {
            let made = match from_team {
                true => team_answer(team, &made_of(name_of(&asked))),
                false => own(&made_of(name_of(&asked))),
            };
            if let Ok(Answer::Made(mut m)) = made
                && is_made(m.subject.kind)
            {
                self.join(&mut m, from_team, project, limit).map_err(err)?;
                (r.chats, r.chats_more) = (m.chats, m.more);
            }
        }
        if let Answer::Made(m) = &mut answer {
            self.join(m, from_team, project, limit).map_err(err)?;
        }
        self.finish(answer, from_team, project, Some(&query))
            .map_err(err)
    }

    // ---------------------------------------------------------------- names

    /// `query` with a card or a published chat named as hae prints it replaced by its key
    /// (T100-006). `Err`: the name is several cards'.
    fn named(&self, query: &Query) -> hae_team::Result<Result<Query, Answer>> {
        let opens = matches!(query, Query::Open { .. } | Query::More { .. });
        let mut query = query.clone();
        let names: Vec<&mut String> = match &mut query {
            Query::Find { .. } => Vec::new(),
            Query::Open { name, .. }
            | Query::Recent { name, .. }
            | Query::More { name, .. }
            | Query::Made { name, .. } => vec![name],
            Query::Path { from, to } => vec![from, to],
        };
        for name in names {
            let bare = name.trim();
            let reference = bare.strip_prefix("s:").unwrap_or(bare);
            if reference.len() == 16 && reference.chars().all(|c| c.is_ascii_hexdigit()) {
                let key = format!("{PUBLISHED}{reference}");
                if self.live(&key)?.is_some() {
                    *name = key;
                }
                continue;
            }
            let found = self.cards_named(bare)?;
            match found.as_slice() {
                [] => {}
                // T107-015: `#13` of a pull request that closes an issue is the pull request; its
                // row as a card is no card of the board.
                [one]
                    if opens
                        && !name.starts_with("card:")
                        && closes(&*self.store, one)?.is_some() =>
                {
                    *name = one.key.replacen("card:", "pr:", 1);
                }
                [one] => *name = one.key.clone(),
                many => {
                    return Ok(Err(Answer::Ambiguous {
                        name: name.clone(),
                        candidates: many.iter().map(|n| NodeRef::of(n, 0.0)).collect(),
                    }));
                }
            }
        }
        Ok(Ok(query))
    }

    /// The cards `[[<host>/]<owner>/]<repository>]#<n>` names; a bare `#<n>` is this project's.
    /// A forge ignores the case of an owner and a repository.
    fn cards_named(&self, name: &str) -> hae_team::Result<Vec<Node>> {
        let name = name.strip_prefix("card:").unwrap_or(name);
        let Some((at, n)) = name.rsplit_once('#') else {
            return Ok(Vec::new());
        };
        if n.is_empty() || !n.chars().all(|c| c.is_ascii_digit()) || at.contains([' ', ':']) {
            return Ok(Vec::new());
        }
        let own = self.repo_id();
        if at.is_empty() {
            let key = own.map(|id| format!("card:{id}#{n}"));
            return Ok(match key {
                Some(key) => self.live(&key)?.into_iter().collect(),
                None => Vec::new(),
            });
        }
        let (whole, tail) = (
            format!("card:{at}#{n}").to_ascii_lowercase(),
            format!("/{at}#{n}").to_ascii_lowercase(),
        );
        let mut found = nodes_of(&*self.store, &[NodeKind::Card])?;
        found.retain(|c| {
            let key = c.key.to_ascii_lowercase();
            key == whole || key.ends_with(&tail)
        });
        // As `/kanban <repo>` reads the name (T103-010): of several, the one on this project's host.
        let host = |id: &str| id.split('/').next().map(str::to_ascii_lowercase);
        if let Some(here) = own.filter(|_| found.len() > 1) {
            let near = |c: &Node| host(c.key.trim_start_matches("card:")) == host(here);
            if found.iter().filter(|c| near(c)).count() == 1 {
                found.retain(near);
            }
        }
        Ok(found)
    }

    fn live(&self, key: &str) -> hae_team::Result<Option<Node>> {
        Ok(self.store.node(key)?.filter(Node::live))
    }

    /// What the project does not have and the team does, under the name the reader used: a commit
    /// by the start of its id, and what [`TeamRead::meant`] finds.
    fn elsewhere(&self, query: &Query) -> hae_team::Result<Option<Answer>> {
        let name = name_of(query);
        let ask = |name: &str| {
            let mut q = query.clone();
            match &mut q {
                Query::Open { name: n, .. }
                | Query::Recent { name: n, .. }
                | Query::More { name: n, .. }
                | Query::Made { name: n, .. } => *n = name.to_owned(),
                Query::Find { .. } | Query::Path { .. } => return None,
            }
            team_answer(&*self.store, &q).ok()
        };
        if commit_key(name).is_some()
            && let Some(answer) = ask(name)
            && is_named(&answer, query, &|q| team_answer(&*self.store, q))
        {
            return Ok(Some(answer));
        }
        let found = self.meant(name, matches!(query, Query::Made { .. }))?;
        Ok(match found.as_slice() {
            [] => None,
            [one] => ask(&one.key),
            many => {
                let mut candidates: Vec<NodeRef> = (many.iter().take(AMBIGUOUS_MAX))
                    .map(|n| NodeRef::of(n, 0.0))
                    .collect();
                label_folders(&mut candidates);
                Some(Answer::Ambiguous {
                    name: name.to_owned(),
                    candidates,
                })
            }
        })
    }

    /// The team's rows that `name` is the name of (T107-002), never the nearest words: a file by
    /// its path or its last part, a symbol whole (`StockStore::add_product`), by its last part or
    /// with its path, a branch, a person's login, a concept (an alias too), a repository. The
    /// best kind of match alone: the same case, then this project's repository, then the whole
    /// name. `made`: only what a chat makes.
    fn meant(&self, name: &str, made: bool) -> hae_team::Result<Vec<Node>> {
        let name = name.trim().trim_start_matches("./");
        let bare = (name.strip_prefix("file:"))
            .or_else(|| name.strip_prefix("sym:"))
            .unwrap_or(name);
        if bare.is_empty() {
            return Ok(Vec::new());
        }
        let mut kinds = vec![NodeKind::Repository, NodeKind::File, NodeKind::Symbol];
        if !made {
            kinds.extend([NodeKind::Person, NodeKind::Branch, NodeKind::Concept]);
        }
        let nodes = nodes_of(&*self.store, &kinds)?;
        let repositories: Vec<&str> = (nodes.iter())
            .filter_map(|n| n.key.strip_prefix("repo:"))
            .collect();
        let own = self.repo_id();
        let mut found: BTreeMap<(bool, bool, bool), Vec<&Node>> = BTreeMap::new();
        for n in &nodes {
            let tail = |at: char| n.key.rsplit(at).next().unwrap_or_default();
            // `<host>/<owner>/<name>:<path>[::<symbol>]`
            let within = (n.key.split_once(':')).and_then(|(_, rest)| {
                (repositories.iter())
                    .find_map(|id| Some((*id, rest.strip_prefix(id)?.strip_prefix(':')?)))
            });
            // Each name it goes by, and whether that is the whole of it.
            let mut names: Vec<(&str, bool)> = vec![(&n.label, true)];
            match n.kind {
                NodeKind::File => names = vec![(&n.label, false)],
                NodeKind::Symbol => names.push((n.label.rsplit("::").next().unwrap_or(""), false)),
                NodeKind::Person => names.push((tail('/'), true)),
                NodeKind::Repository if made => continue,
                NodeKind::Repository => names.push((tail('/'), true)),
                NodeKind::Concept => {
                    names.push((tail(':'), true));
                    let aliases = n.extra["aliases"].as_array().into_iter().flatten();
                    names.extend(aliases.filter_map(|a| Some((a.as_str()?, true))));
                }
                _ => {}
            }
            names.extend(within.map(|(_, path)| (path, true)));
            let elsewhere = within.is_none_or(|(id, _)| own != Some(id));
            let best = (names.iter())
                .filter(|(n, _)| n.eq_ignore_ascii_case(bare))
                .map(|(n, whole)| (*n != bare, elsewhere, !whole))
                .min();
            if let Some(best) = best {
                found.entry(best).or_default().push(n);
            }
        }
        for nodes in found.into_values() {
            let mut standing = Vec::new();
            for n in nodes {
                if self.stands(n)? {
                    standing.push(n.clone());
                }
            }
            if !standing.is_empty() {
                return Ok(standing);
            }
        }
        Ok(Vec::new())
    }

    /// Whether `node` may be named: a file and a symbol stay in the store after their record was
    /// withdrawn, and only one that a standing record holds is found by its name.
    fn stands(&self, node: &Node) -> hae_team::Result<bool> {
        if !matches!(node.kind, NodeKind::File | NodeKind::Symbol) {
            return Ok(true);
        }
        let by = neighbours(&*self.store, node, Relation::Touches, false)?;
        Ok(by.iter().any(|(_, n)| n.kind == NodeKind::Session))
    }

    /// `theirs`, the team store's answer to the same `find`, into the project's own (T107-002):
    /// the rows whose name holds every word, that the project does not have itself. They get up
    /// to a third of the list. Whether there were any.
    fn find(
        &self,
        found: &mut Found,
        theirs: Answer,
        text: &str,
        limit: usize,
        project: Option<&dyn Store>,
    ) -> hae_team::Result<bool> {
        let Answer::Found(theirs) = theirs else {
            return Ok(false);
        };
        let words = terms(text);
        let own: BTreeSet<String> = (found.hits.iter())
            .chain(found.chats.iter().map(|c| &c.chat))
            .filter_map(|n| n.key.strip_prefix("ses:"))
            .map(|id| format!("ses:{}", hae_team::packet::session_ref(&self.hash, id)))
            .collect();
        let mut add = Vec::new();
        for hit in theirs.hits {
            let name = terms(&format!("{} {}", hit.label, name_parts(&hit.label)));
            if !words.iter().all(|w| name.contains(w)) || own.contains(&hit.key) {
                continue;
            }
            let here = match (hit.key.split_once(':'), self.repo_id()) {
                (Some((kind @ ("file" | "sym"), rest)), Some(id)) => (rest.strip_prefix(id))
                    .and_then(|r| r.strip_prefix(':'))
                    .map(|r| format!("{kind}:{r}")),
                _ => Some(hit.key.clone()),
            };
            let have = (project.zip(here))
                .is_some_and(|(p, key)| matches!(p.node(&key), Ok(Some(n)) if n.live()));
            if have || !matches!(self.live(&hit.key)?, Some(n) if self.stands(&n)?) {
                continue;
            }
            add.push(hit);
        }
        found.searched += theirs.searched;
        let any = !add.is_empty();
        if any {
            add.truncate(
                (limit / 3)
                    .max(1)
                    .max(limit.saturating_sub(found.hits.len())),
            );
            found.hits.truncate(limit - add.len());
            found.hits.extend(add);
            found.hits.sort_by(|a, b| b.score.total_cmp(&a.score));
            let hits = &found.hits;
            (found.chats).retain(|c| hits.iter().any(|n| c.is_of(n)));
            label_folders(&mut found.hits);
        }
        Ok(any)
    }

    // ---------------------------------------------------------------- the join

    /// The team store's row of what `node` is in the project's store.
    fn theirs(&self, key: &str, kind: NodeKind) -> hae_team::Result<Option<Node>> {
        let of_repo = |prefix: &str| {
            let rest = key.strip_prefix(prefix)?;
            Some(format!("{prefix}{}:{rest}", self.repo_id()?))
        };
        let key = match kind {
            NodeKind::File => of_repo("file:"),
            // A record names a symbol without the number that tells two of one name apart.
            NodeKind::Symbol => of_repo("sym:").map(|k| match k.rsplit_once('#') {
                Some((k, n)) if n.parse::<u32>().is_ok() => k.to_owned(),
                _ => k,
            }),
            NodeKind::Commit | NodeKind::Card | NodeKind::Branch | NodeKind::PullRequest => {
                Some(key.to_owned())
            }
            _ => None,
        };
        match key {
            Some(key) => self.live(&key),
            None => Ok(None),
        }
    }

    /// The published chats behind `node` (a row of the team store), newest first, each with the
    /// edge that says so: who changed a file or a symbol, whose record names a commit, who worked
    /// on a card or a branch. A read and a proposed link say nothing of the kind.
    fn chats_of(&self, node: &Node) -> hae_team::Result<Vec<(Node, Edge)>> {
        let relation = match node.kind {
            NodeKind::File | NodeKind::Symbol => Relation::Touches,
            NodeKind::Commit => Relation::Produced,
            NodeKind::Card => Relation::Links,
            NodeKind::Branch => Relation::WorksOn,
            _ => return Ok(Vec::new()),
        };
        let mut seen = BTreeSet::new();
        let mut out: Vec<(Node, Edge)> = neighbours(&*self.store, node, relation, false)?
            .into_iter()
            .filter(|(e, n)| {
                n.kind == NodeKind::Session
                    && match node.kind {
                        NodeKind::File => change_of(e).is_some_and(|c| c != "read"),
                        NodeKind::Card => e.counts(),
                        _ => true,
                    }
            })
            .map(|(e, n)| (n, e))
            .collect();
        out.sort_by(|(a, _), (b, _)| {
            (day_of(b), b.valid_from, &a.key).cmp(&(day_of(a), a.valid_from, &b.key))
        });
        out.retain(|(n, _)| seen.insert(n.id));
        Ok(out)
    }

    /// Teammates' chats into `made` (T100-001): the project's own first within a day, a chat this
    /// machine published once, the newest `limit`.
    fn join(
        &self,
        made: &mut Made,
        from_team: bool,
        project: Option<&dyn Store>,
        limit: u32,
    ) -> hae_team::Result<()> {
        if from_team {
            // The team store's own reading of a record: no turns, no journal, one rule here.
            made.chats.clear();
        }
        let subject = match from_team {
            true => self.live(&made.subject.key)?,
            false => self.theirs(&made.subject.key, made.subject.kind)?,
        };
        if let Some(subject) = subject {
            let own: BTreeSet<String> = (made.chats.iter())
                .filter_map(|c| c.session.key.strip_prefix("ses:"))
                .map(|id| format!("ses:{}", hae_team::packet::session_ref(&self.hash, id)))
                .collect();
            let path = made.subject.evidence.path.clone();
            for (chat, e) in self.chats_of(&subject)? {
                if own.contains(&chat.key) {
                    continue;
                }
                let mut commits = match subject.kind {
                    NodeKind::Commit => vec![subject.clone()],
                    _ => self.commits_of(&chat)?,
                };
                if matches!(subject.kind, NodeKind::File | NodeKind::Symbol)
                    && let (Some(project), Some(path)) = (project, &path)
                {
                    commits.retain(|c| touches(project, &c.key, path) != Some(false));
                }
                made.chats.push(MadeIn {
                    day: day_of(&chat),
                    turns: Vec::new(),
                    unknown: commits
                        .is_empty()
                        .then(|| unknown::NOT_IN_RECORD.to_owned()),
                    commits: (commits.iter())
                        .map(|c| {
                            // The project's own row has the commit's subject.
                            let own = project.and_then(|p| p.node(&c.key).ok().flatten());
                            MadeCommit {
                                commit: NodeRef::of(
                                    own.as_ref().filter(|n| n.live()).unwrap_or(c),
                                    0.0,
                                ),
                                how: How::Listed,
                                partly: None,
                            }
                        })
                        .collect(),
                    change: match subject.kind {
                        NodeKind::File => change_of(&e).map(str::to_owned),
                        _ => None,
                    },
                    session: {
                        let mut session = NodeRef::of(&chat, 0.0);
                        session.team.by = chat.author.clone();
                        session
                    },
                });
            }
            made.chats.sort_by(|a, b| b.day.cmp(&a.day));
        }
        made.more += cap(&mut made.chats, limit as usize);
        if !made.chats.is_empty() {
            made.unknown = None;
        } else if is_made(made.subject.kind) {
            made.unknown = Some(format!(
                "{}, and no work record of the team names it",
                unknown::NO_CHAT
            ));
        }
        Ok(())
    }

    fn commits_of(&self, chat: &Node) -> hae_team::Result<Vec<Node>> {
        let mut out: Vec<Node> = neighbours(&*self.store, chat, Relation::Produced, true)?
            .into_iter()
            .map(|(_, n)| n)
            .filter(|n| n.kind == NodeKind::Commit)
            .collect();
        out.sort_by(|a, b| a.key.cmp(&b.key));
        out.dedup_by(|a, b| a.key == b.key);
        Ok(out)
    }

    /// The work record of `chat` (T100-007): what the next person needs of what it holds.
    /// `beside`: the opened node, not named again among the cards.
    fn record(&self, chat: &Node, beside: &str) -> hae_team::Result<Record> {
        let said = |k: &str| {
            (chat.extra.get(k).and_then(|v| v.as_str()))
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        let repository = said("repository");
        let mut files: BTreeMap<String, RecordFile> = BTreeMap::new();
        let mut symbols: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let id = (repository.as_deref())
            .and_then(|r| r.strip_prefix("repo:"))
            .unwrap_or_default();
        for (e, n) in neighbours(&*self.store, chat, Relation::Touches, true)? {
            let of = |prefix: &str| {
                n.key
                    .strip_prefix(prefix)?
                    .strip_prefix(id)?
                    .strip_prefix(':')
            };
            match n.kind {
                NodeKind::File => {
                    if let Some(path) = of("file:") {
                        files.insert(
                            path.to_owned(),
                            RecordFile {
                                path: path.to_owned(),
                                change: change_of(&e).unwrap_or("read").to_owned(),
                                symbols: Vec::new(),
                                more_symbols: (e.extra.get("more_symbols"))
                                    .and_then(serde_json::Value::as_u64)
                                    .map_or(0, |n| n as u32),
                            },
                        );
                    }
                }
                NodeKind::Symbol => {
                    if let Some((path, name)) = of("sym:").and_then(|k| k.split_once("::")) {
                        (symbols.entry(path.to_owned()).or_default()).insert(name.to_owned());
                    }
                }
                _ => {}
            }
        }
        for (path, names) in symbols {
            if let Some(f) = files.get_mut(&path) {
                f.symbols = names.into_iter().collect();
            }
        }
        let mut files: Vec<RecordFile> = files.into_values().collect();
        files.sort_by_key(|f| f.change == "read");
        let files_more = files.len().saturating_sub(RECORD_FILES) as u32;
        files.truncate(RECORD_FILES);
        let cards = neighbours(&*self.store, chat, Relation::Links, true)?
            .into_iter()
            .filter(|(e, n)| n.kind == NodeKind::Card && e.counts() && n.key != beside)
            .map(|(_, n)| NodeRef::of(&n, 0.0))
            .collect();
        Ok(Record {
            chat: NodeRef::of(chat, 0.0),
            day: day_of(chat),
            verdict: said("verdict"),
            repository,
            branch: said("branch"),
            base: said("base"),
            head: said("head"),
            commits: (self.commits_of(chat)?.iter())
                .filter_map(|c| c.key.strip_prefix("commit:"))
                .map(str::to_owned)
                .collect(),
            files,
            files_more,
            cards,
        })
    }

    // ---------------------------------------------------------------- the last pass

    /// The records of an opened node, the marks of `links` members, and every row's part of the
    /// team ([`hae_knowledge::Team`]).
    fn finish(
        &self,
        mut answer: Answer,
        from_team: bool,
        project: Option<&dyn Store>,
        query: Option<&Query>,
    ) -> hae_team::Result<Read> {
        let store = match (from_team, project) {
            (false, Some(project)) => project,
            _ => &*self.store,
        };
        match &mut answer {
            Answer::Opened(o) => {
                let node = match from_team {
                    true => Some(o.node.clone()),
                    false => self.theirs(&o.node.key, o.node.kind)?,
                };
                if let Some(node) = node {
                    o.records = match node.kind {
                        NodeKind::Session => vec![self.record(&node, "")?],
                        _ => (self.chats_of(&node)?.iter().take(RECORDS_MAX))
                            .map(|(chat, _)| self.record(chat, &node.key))
                            .collect::<Result<_, _>>()?,
                    };
                }
                self.own_row(o)?;
                for g in &mut o.groups {
                    let shown = g.nodes.len();
                    mark_links(store, &o.node.key, g, 0, shown)?;
                }
            }
            Answer::More(m) => {
                let limit = match query {
                    Some(Query::More { limit, .. }) => limit.unwrap_or(MORE_LIMIT),
                    _ => MORE_LIMIT,
                };
                let shown = limit.clamp(1, MORE_MAX) as usize;
                mark_links(store, &m.node.key, &mut m.group, m.offset as usize, shown)?;
            }
            Answer::Path(p) => {
                let mut before = p.from.id;
                for (n, relation, _) in &mut p.hops {
                    if *relation == Relation::Links {
                        n.team.link = marks(store, before)?.remove(&n.id).flatten();
                    }
                    before = n.id;
                }
            }
            _ => {}
        }
        for row in answer.rows_mut() {
            self.row(row)?;
        }
        Ok(Read {
            answer,
            from_team,
            joined: false,
        })
    }

    /// The opened node's own part, as [`TeamRead::row`] gives it to every other row.
    fn own_row(&self, o: &mut Opened) -> hae_team::Result<()> {
        let mut this = o.this();
        self.row(&mut this)?;
        (o.team, o.node.evidence) = (this.team, this.evidence);
        Ok(())
    }

    /// T100-003: a card's or pull request's state; whose a published chat is. T100-009: its
    /// record's id is not a chat to open, so it is no evidence to show.
    fn row(&self, row: &mut NodeRef) -> hae_team::Result<()> {
        match row.kind {
            NodeKind::Card | NodeKind::PullRequest => {
                if let Some(n) = self.live(&row.key)? {
                    row.team.state = hae_team::kanban::state_line(
                        &*self.store,
                        &n,
                        self.stalled_days,
                        now_secs(),
                    )?;
                }
            }
            NodeKind::Session if row.key.starts_with(PUBLISHED) => {
                row.evidence.session = None;
                row.team.by = self.live(&row.key)?.and_then(|n| n.author);
            }
            _ => {}
        }
        Ok(())
    }
}

/// The members of a `links` group of `key` that count first, the others marked (T100-004); from
/// `offset`, `shown` of them.
fn mark_links(
    store: &dyn Store,
    key: &str,
    g: &mut Group,
    offset: usize,
    shown: usize,
) -> hae_team::Result<()> {
    let Some(node) = store.node(key)?.filter(|_| g.relation == Relation::Links) else {
        return Ok(());
    };
    let mut marks = marks(store, node.id)?;
    if marks.values().all(Option::is_none) {
        return Ok(());
    }
    // The store gave a page of its own order: the whole group, to put what counts first.
    if g.total as usize > g.nodes.len() {
        let whole = Query::More {
            name: key.to_owned(),
            relation: g.relation,
            outgoing: g.outgoing,
            kind: g.kind,
            offset: 0,
            limit: Some(MORE_MAX),
        };
        // shortcut: past MORE_MAX members the page stays in the store's order; page the store
        // itself by what counts when a card has that many sessions.
        match store.answer(&whole, &Default::default())? {
            Answer::More(m) if offset < m.group.nodes.len() => g.nodes = m.group.nodes,
            _ => return Ok(()),
        }
    }
    for n in &mut g.nodes {
        n.team.link = marks.remove(&n.id).flatten();
    }
    g.nodes.sort_by_key(|n| n.team.link.is_some());
    let page = g.nodes.drain(..).skip(offset).take(shown).collect();
    g.nodes = page;
    Ok(())
}

/// Per node a live `links` edge of `node` reaches: `None` for a link that counts, else what it
/// is. A session its author said is on no card has only refused proposals.
fn marks(store: &dyn Store, node: i64) -> hae_team::Result<BTreeMap<i64, Option<String>>> {
    let mut out: BTreeMap<i64, Option<String>> = BTreeMap::new();
    let no_card = |id: i64| -> hae_team::Result<bool> {
        Ok((store.node_by_id(id)?)
            .is_some_and(|n| n.extra.get("no_card").and_then(|v| v.as_bool()) == Some(true)))
    };
    for e in store.edges_of(node)? {
        if e.relation != Relation::Links || e.valid_to.is_some() {
            continue;
        }
        let other = if e.src == node { e.dst } else { e.src };
        let mark = if e.counts() {
            None
        } else if e.says("unlinked") {
            Some("unlinked")
        } else if e.says("rejected") || no_card(e.src)? {
            Some("rejected")
        } else {
            Some("proposed")
        };
        let slot = out.entry(other).or_insert_with(|| mark.map(str::to_owned));
        if mark.is_none() {
            *slot = None;
        }
    }
    Ok(out)
}

/// Whether `commit` touches `path`, when the project's history has the commit.
fn touches(project: &dyn Store, commit: &str, path: &str) -> Option<bool> {
    let commit = project.node(commit).ok()??;
    let files = neighbours(project, &commit, Relation::Touches, true).ok()?;
    Some((files.iter()).any(|(_, f)| f.key.strip_prefix("file:") == Some(path)))
}

fn change_of(e: &Edge) -> Option<&str> {
    e.extra.get(CHANGE_KEY).and_then(|c| c.as_str())
}

/// A published chat's day (`YYYY-MM-DD`), as its record says it.
fn day_of(chat: &Node) -> String {
    (chat.extra.get("day").and_then(|d| d.as_str()))
        .map_or_else(|| crate::run::date(chat.valid_from), str::to_owned)
}

/// `chats`, newest first, down to `limit`, and how many went: everyone's newest stays before
/// anyone's second (T107-001), or on a busy day a teammate is the one cut.
fn cap(chats: &mut Vec<MadeIn>, limit: usize) -> u32 {
    let more = chats.len().saturating_sub(limit.max(1));
    if more > 0 {
        let mut seen = BTreeSet::new();
        let mut order: Vec<(bool, usize)> = (chats.iter().enumerate())
            .map(|(i, c)| (!seen.insert(c.session.team.by.clone()), i))
            .collect();
        order.sort_unstable();
        let keep: BTreeSet<usize> = (order.iter().take(limit.max(1))).map(|(_, i)| *i).collect();
        let mut i = 0..;
        chats.retain(|_| i.next().is_some_and(|i| keep.contains(&i)));
    }
    more as u32
}

/// Whether `answer` is of what the query's name says, by its key, its label or the end of its
/// key, and not of the nodes with the nearest words.
fn is_named(
    answer: &Answer,
    query: &Query,
    store: &dyn Fn(&Query) -> Result<Answer, String>,
) -> bool {
    let name = name_of(query);
    let made = matches!(query, Query::Made { .. });
    let is = |n: &NodeRef| {
        let key = n.key.as_str();
        let symbol = key.rsplit_once('#').map_or(key, |(k, _)| k);
        (!made || is_made(n.kind) || key == name)
            && (key == name
                || n.label == name
                || path_keys(name).iter().any(|k| k == key)
                || (n.kind == NodeKind::Symbol
                    && (symbol.strip_prefix("sym:") == Some(name)
                        || symbol.ends_with(&format!("::{name}"))))
                || commit_key(name).is_some_and(|c| key.starts_with(&c)))
    };
    match answer {
        Answer::Opened(o) => is(&o.this()),
        Answer::Made(m) => is(&m.subject),
        Answer::More(m) => is(&m.node),
        Answer::Ambiguous { candidates, .. } => candidates.iter().all(is),
        Answer::Recent(_) => {
            let open = Query::Open {
                name: name.to_owned(),
                limit: Some(1),
            };
            store(&open).is_ok_and(|a| is_named(&a, &open, store))
        }
        Answer::Found(_) | Answer::Path(_) => true,
        Answer::NotFound { .. } => false,
    }
}

/// The kinds `made` answers.
fn is_made(kind: NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::File | NodeKind::Symbol | NodeKind::Commit | NodeKind::Card
    )
}

fn made_of(name: &str) -> Query {
    Query::Made {
        name: name.to_owned(),
        limit: Some(u32::MAX),
    }
}

/// The name a query is about (a path's first).
fn name_of(query: &Query) -> &str {
    match query {
        Query::Find { text, .. } => text,
        Query::Open { name, .. }
        | Query::Recent { name, .. }
        | Query::More { name, .. }
        | Query::Made { name, .. } => name,
        Query::Path { from, .. } => from,
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;
    use hae_knowledge::query::for_human;
    use hae_knowledge::{Batch, Evidence, MemStore, NewEdge, NewNode, Origin, Trust};
    use serde_json::{Value, json};

    const BOB: &str = "acct:git.lab/bob";
    const REPO: &str = "repo:git.lab/shop/orders";
    const CARD: &str = "card:git.lab/shop/orders#7";

    fn node(key: &str, kind: NodeKind, label: &str, extra: Value) -> NewNode {
        NewNode {
            key: key.into(),
            kind,
            label: label.into(),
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

    fn edge(src: &str, dst: &str, relation: Relation, trust: Trust, extra: Value) -> NewEdge {
        NewEdge {
            src_key: src.into(),
            dst_key: dst.into(),
            relation,
            origin: Origin::Det,
            source: "team".into(),
            confidence: 1.0,
            evidence: Evidence::default(),
            valid_from: 1,
            trust,
            author: None,
            packet: None,
            extra,
        }
    }

    /// Bob's published chat `n` of `day`, as `hae_team` writes its row.
    fn chat(n: u8, title: &str, day: &str) -> NewNode {
        let key = format!("ses:s:{n:016x}");
        let mut s = node(
            &key,
            NodeKind::Session,
            title,
            json!({"day": day, "repository": REPO, "branch": "7-cancel", "head": "abcdef0"}),
        );
        s.author = Some(BOB.into());
        s.packet = Some("019b0000-0000-7000-8000-000000000001".into());
        s.evidence.session = s.packet.clone();
        s
    }

    fn ses(n: u8) -> String {
        format!("ses:s:{n:016x}")
    }

    /// Two cards `orders#7` (one of another owner), and chats linked to the first in each way.
    fn team(polled: u64) -> TeamRead {
        let store = MemStore::new();
        let mut b = Batch::default();
        b.nodes.push(node("team:t", NodeKind::Team, "t", json!({})));
        for repo in [REPO, "repo:git.lab/lab/orders"] {
            b.nodes.push(node(
                repo,
                NodeKind::Repository,
                repo,
                json!({"forge_polled_at": polled}),
            ));
            b.edges.push(edge(
                repo,
                "team:t",
                Relation::MemberOf,
                Trust::Structural,
                json!({}),
            ));
            let card = format!("card:{}#7", &repo[5..]);
            b.nodes.push(node(
                &card,
                NodeKind::Card,
                "Cancel an order",
                json!({"state": "open", "number": 7, "is_pull": false}),
            ));
            b.edges.push(edge(
                &card,
                repo,
                Relation::InRepository,
                Trust::Structural,
                json!({}),
            ));
        }
        for (n, title, trust, extra) in [
            (
                1,
                "Work on main",
                Trust::Proposed,
                json!({"by": "proposer"}),
            ),
            (2, "Cancel an order", Trust::Structural, json!({})),
            (
                3,
                "Another card's",
                Trust::Confirmed,
                json!({"unlinked": true}),
            ),
        ] {
            b.nodes.push(chat(n, title, "2026-12-20"));
            b.edges
                .push(edge(&ses(n), CARD, Relation::Links, trust, extra));
        }
        store.apply(b, 1).unwrap();
        TeamRead {
            store: Arc::new(store),
            hash: "t".into(),
            stalled_days: 7,
            root: PathBuf::new(),
            repository: OnceLock::from(Some(REPO.to_owned())),
        }
    }

    fn ask(team: &TeamRead, project: &MemStore, q: Query) -> Read {
        let own = |q: &Query| {
            project
                .answer(q, &Default::default())
                .map_err(|e| e.to_string())
        };
        team.answer(&q, Some(project), false, &own).unwrap()
    }

    fn open(name: &str) -> Query {
        Query::Open {
            name: name.into(),
            limit: None,
        }
    }

    /// T100-004: a proposal, a link taken back and a refusal stand after the link that counts,
    /// each said to be what it is; none of them made the card's work.
    #[test]
    fn a_proposed_link_is_not_shown_as_a_link() {
        let (team, project) = (team(now_secs()), MemStore::new());
        let read = ask(&team, &project, open(CARD));
        let Answer::Opened(o) = &read.answer else {
            panic!("{:?}", read.answer)
        };
        let links = (o.groups.iter())
            .find(|g| g.relation == Relation::Links)
            .unwrap();
        let shown: Vec<(&str, Option<&str>)> = (links.nodes.iter())
            .map(|n| (n.label.as_str(), n.team.link.as_deref()))
            .collect();
        assert_eq!(
            shown,
            [
                ("Cancel an order", None),
                ("Work on main", Some("proposed")),
                ("Another card's", Some("unlinked"))
            ]
        );
        assert_eq!(o.records.len(), 1, "only the chat that worked on it");
        let (model, human) = (read.for_model(6_000), for_human(&read.answer));
        assert!(model.contains(r#""link":"proposed""#), "{model}");
        assert!(model.contains("2 of the shown are not a link"), "{model}");
        assert!(human.contains("[proposed, nobody confirmed it]"), "{human}");
        // T100-009: a record's id is not a chat's name.
        assert!(!model.contains("019b0000"), "{model}");
        for q in [
            made_of(CARD),
            Query::Recent {
                name: CARD.into(),
                limit: None,
            },
        ] {
            let read = ask(&team, &project, q);
            let text = for_human(&read.answer);
            assert!(
                text.contains("Cancel an order") && text.contains("1 chat"),
                "{text}"
            );
            assert!(!text.contains("Work on main"), "{text}");
        }
        // The other end, a page of one, and a path across it.
        let read = ask(&team, &project, open(&ses(1)));
        assert!(
            for_human(&read.answer)
                .contains("Cancel an order (card:git.lab/shop/orders#7) [proposed")
        );
        let more = |offset| Query::More {
            name: CARD.into(),
            relation: Relation::Links,
            outgoing: false,
            kind: None,
            offset,
            limit: Some(1),
        };
        let first = for_human(&ask(&team, &project, more(0)).answer);
        assert!(
            first.contains(&ses(2)) && !first.contains(&ses(1)),
            "{first}"
        );
        let second = for_human(&ask(&team, &project, more(1)).answer);
        assert!(
            second.contains(&ses(1)) && second.contains("[proposed"),
            "{second}"
        );
        let path = Query::Path {
            from: ses(1),
            to: CARD.into(),
        };
        let text = for_human(&ask(&team, &project, path).answer);
        assert!(text.contains("[proposed"), "{text}");
    }

    /// T100-003: the state is as old as the last poll of the card's repository, and says so.
    #[test]
    fn a_card_says_how_old_its_state_is() {
        let project = MemStore::new();
        let state = |polled| match ask(&team(polled), &project, open(CARD)).answer {
            Answer::Opened(o) => o.team.state.unwrap(),
            other => panic!("{other:?}"),
        };
        assert_eq!(
            state(now_secs() - 7_300),
            "lane backlog · issue open · the forge as of 2 hours ago"
        );
        let team = team(1);
        team.store
            .apply(
                Batch {
                    nodes: vec![node(REPO, NodeKind::Repository, "orders", json!({}))],
                    ..Batch::default()
                },
                2,
            )
            .unwrap();
        match ask(&team, &project, open(CARD)).answer {
            Answer::Opened(o) => assert!(
                (o.team.state.as_deref().unwrap()).ends_with("not read from the forge yet"),
                "{:?}",
                o.team
            ),
            other => panic!("{other:?}"),
        }
    }

    /// T100-006: every name hae prints for a card, whatever its case; two cards of one name are
    /// both offered; what is no card's name goes on as it was.
    #[test]
    fn a_card_opens_by_the_names_hae_prints() {
        let (team, project) = (team(1), MemStore::new());
        for name in [
            "#7",
            "shop/orders#7",
            "Shop/Orders#7",
            "git.lab/shop/orders#7",
            "card:shop/orders#7",
            CARD,
        ] {
            match ask(&team, &project, open(name)).answer {
                Answer::Opened(o) => assert_eq!(o.node.key, CARD, "{name}"),
                other => panic!("{name}: {other:?}"),
            }
        }
        // The board prints no host: the same name on another one does not hide this project's.
        let far = node(
            "card:hub.example/shop/orders#7",
            NodeKind::Card,
            "Far",
            json!({}),
        );
        let batch = Batch {
            edges: vec![edge(
                &far.key,
                "team:t",
                Relation::MemberOf,
                Trust::Structural,
                json!({}),
            )],
            nodes: vec![far],
            ..Batch::default()
        };
        team.store.apply(batch, 2).unwrap();
        for (name, key) in [
            ("shop/orders#7", CARD),
            (
                "hub.example/shop/orders#7",
                "card:hub.example/shop/orders#7",
            ),
        ] {
            match ask(&team, &project, open(name)).answer {
                Answer::Opened(o) => assert_eq!(o.node.key, key, "{name}"),
                other => panic!("{name}: {other:?}"),
            }
        }
        match ask(&team, &project, open("orders#7")).answer {
            Answer::Ambiguous { candidates, .. } => assert_eq!(candidates.len(), 3),
            other => panic!("{other:?}"),
        }
        match ask(&team, &project, open(&ses(2)[6..])).answer {
            Answer::Opened(o) => assert_eq!(o.node.key, ses(2), "a chat by its bare reference"),
            other => panic!("{other:?}"),
        }
        for name in ["#8", "rders#7", "docs/a.md#heading", "a b#7"] {
            let read = ask(&team, &project, open(name));
            assert!(
                matches!(read.answer, Answer::NotFound { .. }),
                "{name}: {:?}",
                read.answer
            );
        }
    }

    /// T100-001: a chat this machine published is shown once, as its own; a teammate's read of
    /// the file is not a change of it; a commit that touches other files is not the file's.
    #[test]
    fn teammates_chats_join_the_readers_own() {
        let team = team(1);
        let file = "file:git.lab/shop/orders:src/cancel.rs";
        let mine = hae_team::packet::session_ref("t", "s1");
        let mut b = Batch::default();
        b.nodes
            .push(node(file, NodeKind::File, "cancel.rs", json!({})));
        let mut own = chat(9, "Mine", "2026-12-21");
        own.key = format!("ses:{mine}");
        b.nodes.push(own);
        for (chat, change) in [
            (format!("ses:{mine}"), "edited"),
            (ses(1), "read"),
            (ses(2), "edited"),
        ] {
            b.edges.push(edge(
                &chat,
                file,
                Relation::Touches,
                Trust::Structural,
                json!({"change": change}),
            ));
        }
        for sha in ["commit:aaaaaaa", "commit:bbbbbbb"] {
            b.nodes
                .push(node(sha, NodeKind::Commit, &sha[7..], json!({})));
            b.edges.push(edge(
                &ses(2),
                sha,
                Relation::Produced,
                Trust::Structural,
                json!({"how": "listed"}),
            ));
        }
        team.store.apply(b, 2).unwrap();

        let project = MemStore::new();
        let mut b = Batch::default();
        let mut path = node("file:src/cancel.rs", NodeKind::File, "cancel.rs", json!({}));
        path.evidence.path = Some("src/cancel.rs".into());
        b.nodes.push(path);
        b.nodes.push(node(
            "file:README.md",
            NodeKind::File,
            "README.md",
            json!({}),
        ));
        b.nodes
            .push(node("ses:s1", NodeKind::Session, "My own title", json!({})));
        let mut call = node("call:s1/1/a", NodeKind::Call, "edit", json!({}));
        call.evidence.session = Some("s1".into());
        b.nodes.push(call);
        let mut change = edge(
            "call:s1/1/a",
            "file:src/cancel.rs",
            Relation::Touches,
            Trust::Structural,
            json!({"change": "edited"}),
        );
        change.evidence = Evidence {
            session: Some("s1".into()),
            turn: Some(1),
            ..Evidence::default()
        };
        b.edges.push(change);
        for (sha, subject, touched) in [
            ("commit:aaaaaaa", "Cancel once", "file:src/cancel.rs"),
            ("commit:bbbbbbb", "Say it in the README", "file:README.md"),
        ] {
            b.nodes
                .push(node(sha, NodeKind::Commit, subject, json!({})));
            b.edges.push(edge(
                sha,
                touched,
                Relation::Touches,
                Trust::Structural,
                json!({}),
            ));
        }
        project.apply(b, 2).unwrap();

        match ask(&team, &project, made_of("src/cancel.rs")).answer {
            Answer::Made(m) => {
                let mut chats: Vec<(&str, Option<&str>)> = (m.chats.iter())
                    .map(|c| (c.session.label.as_str(), c.change.as_deref()))
                    .collect();
                chats.sort_unstable();
                assert_eq!(
                    chats,
                    [("Cancel an order", Some("edited")), ("My own title", None)]
                );
                let theirs = m.chats.iter().find(|c| c.change.is_some()).unwrap();
                assert_eq!(theirs.commits.len(), 1);
                assert_eq!(theirs.commits[0].commit.label, "Cancel once");
                assert_eq!(theirs.commits[0].how, How::Listed);
            }
            other => panic!("{other:?}"),
        }
        // A file nobody published says which places were asked.
        match ask(&team, &project, made_of("README.md")).answer {
            Answer::Made(m) => assert_eq!(
                m.unknown.as_deref(),
                Some("no chat on this machine changed it, and no work record of the team names it")
            ),
            other => panic!("{other:?}"),
        }
        // What the project's map does not have, under the reader's own name for it.
        let empty = MemStore::new();
        for name in ["src/cancel.rs", "file:src/cancel.rs", "aaaaaaa"] {
            let read = ask(&team, &empty, made_of(name));
            assert!(
                read.from_team && for_human(&read.answer).contains("Cancel an order"),
                "{name}: {:?}",
                read.answer
            );
        }
    }

    /// Bob's records of `days` chats on `src/money.py` of the project's repository and of another
    /// one, each with its symbols; one chat's edges are gone (a withdrawn record).
    fn published(team: &TeamRead, days: u8) {
        let mut b = Batch::default();
        let other = "git.lab/shop/contracts";
        let touches = |b: &mut Batch, n: u8, key: &str| {
            let extra = json!({"change": "edited"});
            let link = edge(&ses(n), key, Relation::Touches, Trust::Structural, extra);
            b.edges.push(link);
        };
        let joined = |b: &mut Batch, src: &str, dst: &str, relation| {
            b.edges
                .push(edge(src, dst, relation, Trust::Structural, json!({})));
        };
        for (repo, path, symbol) in [
            (&REPO[5..], "src/money.py", "Money::add"),
            (other, "src/money.py", "Money::add"),
            (other, "errors/codes.py", "ErrorBody"),
            (other, "gone/secret_plan.py", "SecretPlan"),
        ] {
            let file = format!("file:{repo}:{path}");
            let name = path.rsplit('/').next().unwrap();
            let mut f = node(&file, NodeKind::File, name, json!({}));
            f.evidence.path = Some(path.into());
            b.nodes.push(f);
            let symbol_key = format!("sym:{repo}:{path}::{symbol}");
            b.nodes
                .push(node(&symbol_key, NodeKind::Symbol, symbol, json!({})));
            joined(
                &mut b,
                &file,
                &format!("repo:{repo}"),
                Relation::InRepository,
            );
            joined(&mut b, &file, &symbol_key, Relation::Defines);
            if path.starts_with("gone/") {
                continue;
            }
            for n in 0..days {
                touches(&mut b, 10 + n, &file);
                touches(&mut b, 10 + n, &symbol_key);
            }
        }
        for n in 0..days {
            let title = format!("Round money {n}");
            b.nodes
                .push(chat(10 + n, &title, &format!("2026-12-{:02}", 10 + n)));
        }
        b.nodes.push(node(
            &format!("repo:{other}"),
            NodeKind::Repository,
            "shop/contracts",
            json!({}),
        ));
        b.nodes.push(node(
            "person:git.lab/bob",
            NodeKind::Person,
            "bob",
            json!({}),
        ));
        b.nodes.push(node(
            &format!("branch:{}@7-cancel", &REPO[5..]),
            NodeKind::Branch,
            "7-cancel",
            json!({}),
        ));
        b.nodes.push(node(
            "concept:money",
            NodeKind::Concept,
            "Money",
            json!({"status": "active", "aliases": ["Minor units"]}),
        ));
        let branch = format!("branch:{}@7-cancel", &REPO[5..]);
        joined(
            &mut b,
            "repo:git.lab/shop/contracts",
            "team:t",
            Relation::MemberOf,
        );
        joined(&mut b, "person:git.lab/bob", REPO, Relation::WorksOn);
        joined(&mut b, &branch, REPO, Relation::InRepository);
        joined(&mut b, &ses(10), "concept:money", Relation::About);
        team.store.apply(b, 2).unwrap();
    }

    fn opened(read: &Read) -> &str {
        match &read.answer {
            Answer::Opened(o) => &o.node.key,
            other => panic!("{other:?}"),
        }
    }

    /// T107-001: with more chats than the answer holds, a teammate's is still among them and
    /// the rest are counted.
    #[test]
    fn t107_001_made_keeps_the_teammate_and_counts_the_rest() {
        let team = team(now_secs());
        published(&team, 1);
        // 24 chats of this machine on the file, all newer than bob's.
        let project = MemStore::new();
        let mut b = Batch::default();
        let mut f = node("file:src/money.py", NodeKind::File, "money.py", json!({}));
        f.evidence.path = Some("src/money.py".into());
        b.nodes.push(f);
        for n in 0..24 {
            let key = format!("ses:mine{n:02}");
            let mut s = node(&key, NodeKind::Session, &format!("Mine {n}"), json!({}));
            s.valid_from = 1_797_800_000 + n;
            b.nodes.push(s);
            let mut call = node(
                &format!("call:mine{n:02}/1/a"),
                NodeKind::Call,
                "edit",
                json!({}),
            );
            call.evidence.session = Some(format!("mine{n:02}"));
            b.nodes.push(call);
            let extra = json!({"change": "edited"});
            let mut link = edge(
                &format!("call:mine{n:02}/1/a"),
                "file:src/money.py",
                Relation::Touches,
                Trust::Structural,
                extra,
            );
            link.evidence = Evidence {
                session: Some(format!("mine{n:02}")),
                turn: Some(1),
                ..Evidence::default()
            };
            b.edges.push(link);
        }
        project.apply(b, 1).unwrap();
        let read = ask(
            &team,
            &project,
            Query::Made {
                name: "src/money.py".into(),
                limit: None,
            },
        );
        let Answer::Made(m) = &read.answer else {
            panic!("{:?}", read.answer)
        };
        assert_eq!((m.chats.len(), m.more), (20, 5), "{m:?}");
        assert!(m.chats.iter().any(|c| c.session.team.by.is_some()));
        let text = for_human(&read.answer);
        assert!(text.contains("25 chats, 20 shown"), "{text}");
        assert!(read.for_model(6_000).contains("25 chats, 20 shown"));
    }

    /// T107-002: what a teammate's record names is found by its bare name, its path, its last
    /// part or its project key, in a clone whose own store has nothing; this project's own
    /// repository comes before another; what no standing record holds is not found.
    #[test]
    fn t107_002_a_teammates_things_go_by_their_names() {
        let (team, project) = (team(now_secs()), MemStore::new());
        published(&team, 1);
        let mine = "file:git.lab/shop/orders:src/money.py";
        for (name, key) in [
            ("money.py", mine),
            ("src/money.py", mine),
            ("file:src/money.py", mine),
            ("add", "sym:git.lab/shop/orders:src/money.py::Money::add"),
            (
                "Money::add",
                "sym:git.lab/shop/orders:src/money.py::Money::add",
            ),
            (
                "sym:src/money.py::Money::add",
                "sym:git.lab/shop/orders:src/money.py::Money::add",
            ),
            (
                "ErrorBody",
                "sym:git.lab/shop/contracts:errors/codes.py::ErrorBody",
            ),
            ("codes.py", "file:git.lab/shop/contracts:errors/codes.py"),
            ("bob", "person:git.lab/bob"),
            ("7-cancel", "branch:git.lab/shop/orders@7-cancel"),
            ("money", "concept:money"),
            ("minor units", "concept:money"),
            ("contracts", "repo:git.lab/shop/contracts"),
        ] {
            let read = ask(&team, &project, open(name));
            assert_eq!(opened(&read), key, "{name}");
            assert!(read.holds_team(), "{name}");
        }
        for name in ["SecretPlan", "secret_plan.py", "gone/secret_plan.py"] {
            let read = ask(&team, &project, open(name));
            assert!(
                matches!(read.answer, Answer::NotFound { .. }),
                "{name}: {:?}",
                read.answer
            );
        }
        let made = for_human(&ask(&team, &project, made_of("ErrorBody")).answer);
        assert!(made.contains("Round money 0"), "{made}");
    }

    /// T107-002: `find` of the project has the team's rows of that name too, and says no
    /// withdrawn one.
    #[test]
    fn t107_002_find_has_the_teams_rows() {
        let (team, project) = (team(now_secs()), MemStore::new());
        published(&team, 1);
        let find = |text: &str| {
            let q = Query::Find {
                text: text.into(),
                kinds: Vec::new(),
                limit: None,
                scope: hae_knowledge::Scope::Project,
            };
            let read = ask(&team, &project, q);
            let Answer::Found(f) = &read.answer else {
                panic!("{:?}", read.answer)
            };
            let keys: Vec<String> = f.hits.iter().map(|h| h.key.clone()).collect();
            (read.joined, keys)
        };
        let (joined, keys) = find("ErrorBody");
        assert!(joined);
        assert_eq!(
            keys,
            ["sym:git.lab/shop/contracts:errors/codes.py::ErrorBody"]
        );
        assert!(find("money").1.contains(&"concept:money".to_owned()));
        assert_eq!(find("SecretPlan"), (false, Vec::new()));
    }

    /// T107-015: `#<n>` of a pull request that closes an issue opens the pull request, not the
    /// row it has as a card.
    #[test]
    fn t107_015_a_pull_request_on_its_issue_opens_as_one() {
        let (team, project) = (team(now_secs()), MemStore::new());
        let mut b = Batch::default();
        let (card, pr) = ("card:git.lab/shop/orders#8", "pr:git.lab/shop/orders#8");
        let extra = json!({"state": "merged", "number": 8, "is_pull": true});
        b.nodes
            .push(node(card, NodeKind::Card, "Cancel (#7)", extra.clone()));
        b.nodes
            .push(node(pr, NodeKind::PullRequest, "Cancel (#7)", extra));
        for (src, relation) in [(card, Relation::Closes), (pr, Relation::Links)] {
            b.edges
                .push(edge(src, CARD, relation, Trust::Structural, json!({})));
        }
        team.store.apply(b, 2).unwrap();
        for name in ["#8", "orders#8", "shop/orders#8"] {
            assert_eq!(opened(&ask(&team, &project, open(name))), pr, "{name}");
        }
        assert_eq!(opened(&ask(&team, &project, open(card))), card);
    }
}
