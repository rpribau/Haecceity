//! [`MemStore`]: a correct, simple, in-memory [`Store`] (KC0b, FROZEN during the wave). Every
//! package tests against it; KC1 keeps it as the double beside its SQLite store. It follows the
//! `Store::apply` order and the resolution rules of §3.1 and §5.3 exactly, with simple scoring:
//! `Find` and the name fallback score a node by its terms (3 for each term in the label, 1 for
//! each in the text, every term required); seeds are ignored (no PageRank).

use crate::map::{DocAreaFact, Labelled, MapFacts, PackageFact};
use crate::query::{
    AMBIGUOUS_MAX, Answer, ChatChange, DEFAULT_LIMIT, Found, GROUP_LIMIT, Group, MADE_LIMIT,
    MAX_LIMIT, NodeRef, Opened, Overview, PATH_DEPTH, PathAnswer, Query, RECENT_CHATS, Recent,
    Seeds, commit_key, disambiguate, group_of, hidden, more_of, overview_of, path_keys,
    sort_groups, terms, why_of,
};
use crate::store::{Dropped, Result, Store};
use crate::types::{
    Applied, Batch, CHANGE_KEY, Derive, Edge, Evidence, FileSeen, Forgotten, How, KnowledgeError,
    Made, MadeCommit, MadeHunk, MadeIn, MadeTurn, NewEdge, Node, NodeKind, Origin, Relation, Stats,
    UnresolvedRef, forgotten_sha,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

type EdgeKey = (i64, i64, Relation, (String, i64, String, i64));

#[derive(Default)]
pub struct MemStore {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    next_node: i64,
    next_edge: i64,
    nodes: BTreeMap<i64, Node>,
    by_key: HashMap<String, i64>,
    /// Edge, its `source`.
    edges: BTreeMap<i64, (Edge, String)>,
    edge_ids: HashMap<EdgeKey, i64>,
    refs: Vec<UnresolvedRef>,
    files: BTreeMap<String, FileSeen>,
    sessions: BTreeMap<String, (u32, u32)>,
    /// `sessions_seen.form` (format 5, CH1).
    forms: BTreeMap<String, i8>,
    /// The `forgotten` tombstones: hex SHA-256 of each forgotten session id (§9.4).
    forgotten: BTreeSet<String>,
    budget: BTreeMap<String, (u64, u32)>,
    last_build_at: Option<u64>,
}

impl MemStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Inner {
    fn live(&self, key: &str) -> Option<&Node> {
        self.by_key
            .get(key)
            .and_then(|id| self.nodes.get(id))
            .filter(|n| n.live())
    }

    fn live_edges(&self) -> impl Iterator<Item = &Edge> {
        self.edges
            .values()
            .map(|(e, _)| e)
            .filter(|e| e.valid_to.is_none())
    }

    fn edges_of(&self, id: i64) -> Vec<Edge> {
        self.live_edges()
            .filter(|e| e.src == id || e.dst == id)
            .cloned()
            .collect()
    }

    /// The node and edge ids a purge at `before` deletes, at most `limit` of each kind (KRET; the
    /// rule of `SqliteStore`; this store keeps no expired file rows).
    fn purged(&self, before: u64, limit: u64) -> (HashSet<i64>, HashSet<i64>) {
        let limit = usize::try_from(limit).unwrap_or(usize::MAX);
        let nodes: HashSet<i64> = (self.nodes.values())
            // A rejected node is never purged (T49-005): its row is the mark.
            .filter(|n| n.extra["rejected"] != serde_json::json!(true))
            .filter(|n| n.expired_at.is_some_and(|t| t < before) && self.degree(n.id) == 0)
            .map(|n| n.id)
            .take(limit)
            .collect();
        let dead = || {
            self.edges
                .values()
                .map(|(e, _)| e)
                .filter(|e| e.valid_to.is_some())
        };
        let old = dead()
            .filter(|e| e.valid_to.is_some_and(|t| t < before))
            .take(limit);
        let near = dead().filter(|e| nodes.contains(&e.src) || nodes.contains(&e.dst));
        let edges = old.chain(near).map(|e| e.id).collect();
        (nodes, edges)
    }

    fn degree(&self, id: i64) -> usize {
        self.live_edges()
            .filter(|e| e.src == id || e.dst == id)
            .count()
    }

    fn expire_node(&mut self, id: i64, now: u64) -> u64 {
        self.expire_node_but(id, now, false)
    }

    /// The rule of `SqliteStore`'s `expire_node_but` (T102-004).
    fn expire_node_but(&mut self, id: i64, now: u64, keep_chats: bool) -> u64 {
        let Some(node) = self.nodes.get_mut(&id).filter(|n| n.live()) else {
            return 0;
        };
        node.valid_to = Some(now);
        node.expired_at = Some(now);
        for (e, source) in self.edges.values_mut() {
            let of_chat = source == crate::observe::SOURCE
                && e.relation == Relation::Touches
                && e.evidence.session.is_some();
            if e.valid_to.is_none() && (e.src == id || e.dst == id) && !(keep_chats && of_chat) {
                e.valid_to = Some(now);
            }
        }
        1
    }

    fn expire_edge(&mut self, id: i64, now: u64) {
        if let Some((e, _)) = self.edges.get_mut(&id)
            && e.valid_to.is_none()
        {
            e.valid_to = Some(now);
        }
    }

    /// Every live `det` node and edge of `path` not kept; the number of nodes expired.
    fn expire_file(
        &mut self,
        path: &str,
        keep_nodes: &HashSet<&str>,
        keep_edges: &HashSet<EdgeKey>,
        now: u64,
    ) -> u64 {
        let of_path = |ev: &Evidence| ev.path.as_deref() == Some(path);
        let nodes: Vec<i64> = (self.nodes.values())
            .filter(|n| n.live() && n.origin == Origin::Det && of_path(&n.evidence))
            .filter(|n| !keep_nodes.contains(n.key.as_str()))
            .map(|n| n.id)
            .collect();
        // CH2: a chat's own edges (`source` `engine`: a change's hunks, `Turn touches Symbol`)
        // name the file but are the chat's record, not the file's: a re-extraction keeps them.
        let edges: Vec<i64> = (self.edges.values())
            .filter(|(e, source)| {
                e.valid_to.is_none() && e.origin == Origin::Det && source != crate::observe::SOURCE
            })
            .filter(|(e, _)| of_path(&e.evidence) && !keep_edges.contains(&edge_key(e)))
            .map(|(e, _)| e.id)
            .collect();
        edges.into_iter().for_each(|e| self.expire_edge(e, now));
        let gone = keep_nodes.is_empty();
        (nodes.into_iter())
            .map(|n| self.expire_node_but(n, now, gone))
            .sum()
    }

    /// The batch edge's identity when both ends exist (live or not).
    fn new_edge_key(&self, e: &NewEdge) -> Option<EdgeKey> {
        let src = *self.by_key.get(&e.src_key)?;
        let dst = *self.by_key.get(&e.dst_key)?;
        Some((src, dst, e.relation, e.evidence.identity()))
    }

    /// Insert or revive-and-update by identity; `false` when an end is not a live node.
    fn upsert_edge(&mut self, e: &NewEdge, applied: &mut Applied) -> bool {
        let (Some(src), Some(dst)) = (self.live(&e.src_key), self.live(&e.dst_key)) else {
            return false;
        };
        let key = (src.id, dst.id, e.relation, e.evidence.identity());
        let edge = Edge {
            id: 0,
            src: src.id,
            dst: dst.id,
            relation: e.relation,
            origin: e.origin,
            confidence: e.confidence,
            evidence: e.evidence.clone(),
            valid_from: e.valid_from,
            valid_to: None,
            trust: e.trust.capped(e.origin),
            author: e.author.clone(),
            packet: e.packet.clone(),
            extra: e.extra.clone(),
        };
        if let Some(id) = self.edge_ids.get(&key).copied() {
            // §3.4 (audit F3): a live row's trust is never lowered; a restatement below it only
            // refreshes `observed_at`, which `MemStore` does not keep.
            if self.edges[&id].0.live_above(edge.trust) {
                applied.updated += 1;
                return true;
            }
            let slot = self.edges.get_mut(&id).expect("indexed edge");
            *slot = (Edge { id, ..edge }, e.source.clone());
            applied.updated += 1;
        } else {
            self.next_edge += 1;
            let id = self.next_edge;
            self.edges
                .insert(id, (Edge { id, ..edge }, e.source.clone()));
            self.edge_ids.insert(key, id);
            applied.inserted += 1;
        }
        true
    }

    fn package_of(&self, path: &str) -> Option<String> {
        (self.nodes.values())
            .filter(|n| n.live() && n.kind == NodeKind::Package)
            .filter_map(|n| {
                let dir = n.key.strip_prefix("pkg:")?;
                (dir == "." || path == dir || path.starts_with(&format!("{dir}/")))
                    .then(|| (if dir == "." { 0 } else { dir.len() + 1 }, n.key.clone()))
            })
            .max()
            .map(|(_, k)| k)
    }

    /// §3.1 name resolution of one ref; `true` when it resolved to at least one symbol.
    fn resolve_ref(&mut self, r: &UnresolvedRef, now: u64) -> bool {
        let Some(src) = self.live(&r.src_key).cloned() else {
            return false;
        };
        let src_path = src.evidence.path.clone().unwrap_or_default();
        let symbols: Vec<&Node> = (self.nodes.values())
            .filter(|n| n.live() && n.kind == NodeKind::Symbol && n.label == r.name)
            .collect();
        let same_file: Vec<(String, f32)> = (symbols.iter())
            .filter(|n| n.evidence.path.as_deref() == Some(src_path.as_str()))
            .map(|n| (n.key.clone(), 1.0))
            .collect();
        let targets = if !same_file.is_empty() {
            same_file
        } else {
            let package = self.package_of(&src_path);
            let same_package: Vec<String> = (symbols.iter())
                .filter(|n| {
                    package.is_some()
                        && self.package_of(n.evidence.path.as_deref().unwrap_or_default())
                            == package
                })
                .map(|n| n.key.clone())
                .collect();
            if (1..=5).contains(&same_package.len()) {
                let c = 0.7 / same_package.len() as f32;
                same_package.into_iter().map(|k| (k, c)).collect()
            } else {
                Vec::new()
            }
        };
        let evidence = Evidence {
            path: Some(src_path),
            start: Some(r.start),
            end: Some(r.end),
            ..Evidence::default()
        };
        // Earlier resolutions of this ref that are no longer targets expire: same source,
        // relation and start, and a target labelled with this ref's name (KC1 amendment: two refs
        // on one line, `foo(bar())`, must not expire each other's edges).
        let target_ids: HashSet<i64> = targets
            .iter()
            .filter_map(|(k, _)| self.by_key.get(k))
            .copied()
            .collect();
        let stale: Vec<i64> = (self.edges.values())
            .filter(|(e, source)| {
                e.valid_to.is_none()
                    && source == "resolve"
                    && e.src == src.id
                    && e.relation == r.relation
                    && e.evidence.start == Some(r.start)
                    && self.nodes.get(&e.dst).is_some_and(|n| n.label == r.name)
                    && !target_ids.contains(&e.dst)
            })
            .map(|(e, _)| e.id)
            .collect();
        stale.into_iter().for_each(|id| self.expire_edge(id, now));
        let mut sink = Applied::default();
        for (dst_key, confidence) in &targets {
            self.upsert_edge(
                &NewEdge {
                    src_key: r.src_key.clone(),
                    dst_key: dst_key.clone(),
                    relation: r.relation,
                    origin: Origin::Det,
                    source: "resolve".into(),
                    confidence: *confidence,
                    evidence: evidence.clone(),
                    valid_from: now,
                    trust: crate::Trust::Structural,
                    author: None,
                    packet: None,
                    extra: serde_json::json!({}),
                },
                &mut sink,
            );
        }
        !targets.is_empty()
    }

    fn derive_about(&mut self, session: &str, turn: u32, paths: &[String], now: u64) {
        let Some(turn_node) = self.live(&format!("turn:{session}/{turn}")).cloned() else {
            return;
        };
        let evidence = Evidence {
            session: Some(session.to_owned()),
            turn: Some(turn),
            ..Evidence::default()
        };
        let mut sink = Applied::default();
        for path in paths {
            let Some(file) = self.live(&format!("file:{path}")) else {
                continue;
            };
            let modules = self.parents_of_kind(file.id, NodeKind::Module);
            for module in modules {
                let edge = det_edge(
                    &turn_node.key,
                    &module,
                    Relation::About,
                    evidence.clone(),
                    now,
                );
                self.upsert_edge(&edge, &mut sink);
            }
        }
        let Some(ses) = self.live(&format!("ses:{session}")).cloned() else {
            return;
        };
        let prefix = format!("turn:{session}/");
        let turns: HashSet<i64> = (self.nodes.values())
            .filter(|n| n.live() && n.kind == NodeKind::Turn && n.key.starts_with(&prefix))
            .map(|n| n.id)
            .collect();
        let modules: Vec<i64> = (self.live_edges())
            .filter(|e| e.relation == Relation::About && turns.contains(&e.src))
            .map(|e| e.dst)
            .collect();
        let mut counts: BTreeMap<String, u32> = BTreeMap::new();
        for module in modules {
            for package in self.parents_of_kind(module, NodeKind::Package) {
                *counts.entry(package).or_default() += 1;
            }
        }
        let mut ranked: Vec<(String, u32)> = counts.into_iter().collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let top: Vec<String> = ranked.into_iter().take(3).map(|(k, _)| k).collect();
        let top_ids: HashSet<i64> = top
            .iter()
            .filter_map(|k| self.by_key.get(k))
            .copied()
            .collect();
        let stale: Vec<i64> = (self.live_edges())
            .filter(|e| {
                e.src == ses.id && e.relation == Relation::About && !top_ids.contains(&e.dst)
            })
            .map(|e| e.id)
            .collect();
        stale.into_iter().for_each(|id| self.expire_edge(id, now));
        let evidence = Evidence {
            session: Some(session.to_owned()),
            ..Evidence::default()
        };
        for package in top {
            let edge = det_edge(&ses.key, &package, Relation::About, evidence.clone(), now);
            self.upsert_edge(&edge, &mut sink);
        }
    }

    /// Keys of live `kind` nodes that `contains` node `id`.
    /// `Derive::DocAreas`, as the SQLite store's `derive_doc_areas`.
    fn derive_doc_areas(&mut self, now: u64) {
        let areas: Vec<String> = (self.nodes.values())
            .filter(|n| n.live() && n.kind == NodeKind::DocArea)
            .map(|n| n.key.clone())
            .collect();
        let dirs: HashSet<&str> = areas
            .iter()
            .filter_map(|k| k.strip_prefix("docarea:"))
            .collect();
        let mut want: HashSet<(String, String)> = HashSet::new();
        for dir in &dirs {
            if let Some(parent) = crate::extract::doc_area_parent(dir, &dirs) {
                want.insert((parent, format!("docarea:{dir}")));
            }
        }
        let old: Vec<(i64, String, String)> = (self.edges.values())
            .filter(|(e, source)| e.valid_to.is_none() && source == "nest")
            .map(|(e, _)| {
                (
                    e.id,
                    self.nodes[&e.src].key.clone(),
                    self.nodes[&e.dst].key.clone(),
                )
            })
            .collect();
        for (id, src, dst) in old {
            if !want.remove(&(src, dst)) {
                self.expire_edge(id, now);
            }
        }
        let mut sink = Applied::default();
        let mut want: Vec<(String, String)> = want.into_iter().collect();
        want.sort();
        for (src, dst) in want {
            let evidence = crate::extract::nest_evidence(&dst);
            let mut edge = det_edge(&src, &dst, Relation::Contains, evidence, now);
            edge.source = "nest".into();
            self.upsert_edge(&edge, &mut sink);
        }
    }

    /// `Derive::Change`, as the SQLite store's `derive_change`.
    fn derive_change(
        &mut self,
        (session, turn, seq): (&str, u32, u32),
        path: &str,
        hunks: &[(u32, u32)],
        now: u64,
    ) {
        let (Some(call), Some(file)) = (
            self.live(&format!("call:{session}/{turn}/{seq}"))
                .map(|n| n.id),
            self.live(&format!("file:{path}")).map(|n| n.id),
        ) else {
            return;
        };
        let on = |e: &Edge| e.src == call && e.dst == file && e.relation == Relation::Touches;
        if self
            .live_edges()
            .any(|e| on(e) && e.evidence.path.as_deref() == Some(path))
        {
            let plain: Vec<i64> = (self.live_edges())
                .filter(|e| on(e) && e.evidence.path.is_none())
                .map(|e| e.id)
                .collect();
            plain.into_iter().for_each(|id| self.expire_edge(id, now));
        }
        let Some(turn_key) = self
            .live(&format!("turn:{session}/{turn}"))
            .map(|n| n.key.clone())
        else {
            return;
        };
        let mut symbols: Vec<(String, u32, u32)> = (self.nodes.values())
            .filter(|n| n.live() && n.kind == NodeKind::Symbol)
            .filter(|n| n.evidence.path.as_deref() == Some(path))
            .filter_map(|n| {
                let start = n.evidence.start?;
                Some((n.key.clone(), start, n.evidence.end.unwrap_or(start)))
            })
            .collect();
        symbols.sort();
        let mut sink = Applied::default();
        for (key, start, end) in symbols {
            for &(a, b) in hunks.iter().filter(|(a, b)| *a <= end && start <= *b) {
                let evidence = Evidence {
                    path: Some(path.to_owned()),
                    start: Some(a),
                    end: Some(b),
                    session: Some(session.to_owned()),
                    turn: Some(turn),
                    ..Evidence::default()
                };
                let mut edge = det_edge(&turn_key, &key, Relation::Touches, evidence, now);
                edge.source = crate::observe::SOURCE.into();
                self.upsert_edge(&edge, &mut sink);
            }
        }
    }

    /// `Derive::Produced`, as the SQLite store's `derive_produced`.
    fn derive_produced(&mut self, session: Option<&str>, now: u64) {
        use crate::prov::{BLOB_KEY, BYTES_KEY, ChangeRow, CommitRow};
        let change_edges: Vec<(String, ChangeRow)> = (self.edges.values())
            .filter(|(e, source)| {
                e.valid_to.is_none()
                    && e.relation == Relation::Touches
                    && source == crate::observe::SOURCE
                    && e.evidence.path.is_some()
                    && e.extra.get(CHANGE_KEY).is_some()
            })
            .filter_map(|(e, _)| {
                let src = self
                    .nodes
                    .get(&e.src)
                    .filter(|n| n.kind == NodeKind::Call)?;
                let dst = self
                    .nodes
                    .get(&e.dst)
                    .filter(|n| n.kind == NodeKind::File)?;
                let session = e
                    .evidence
                    .session
                    .clone()
                    .or(src.evidence.session.clone())?;
                Some((
                    session,
                    ChangeRow {
                        path: dst.key.strip_prefix("file:")?.to_owned(),
                        blob: e.extra[BLOB_KEY].as_str().map(str::to_owned),
                        bytes: e.extra[BYTES_KEY].as_u64(),
                        at: e.valid_from,
                    },
                ))
            })
            .collect();
        let commits: Vec<CommitRow> = (self.edges.values())
            .map(|(e, _)| e)
            .filter(|e| e.relation == Relation::Touches)
            .filter(|e| e.valid_to.is_none() || !self.nodes[&e.dst].live())
            .filter_map(|e| {
                let src = self
                    .nodes
                    .get(&e.src)
                    .filter(|n| n.live() && n.kind == NodeKind::Commit)?;
                let dst = self
                    .nodes
                    .get(&e.dst)
                    .filter(|n| n.kind == NodeKind::File)?;
                Some(CommitRow {
                    sha: src.key.strip_prefix("commit:")?.to_owned(),
                    time: src.valid_from,
                    path: dst.key.strip_prefix("file:")?.to_owned(),
                    blob: e.extra[BLOB_KEY].as_str().map(str::to_owned),
                })
            })
            .collect();
        let sessions: BTreeSet<String> = match session {
            Some(s) => [s.to_owned()].into(),
            None => change_edges.iter().map(|(s, _)| s.clone()).collect(),
        };
        let mut sink = Applied::default();
        for session in sessions {
            let Some(ses) = self.live(&format!("ses:{session}")).cloned() else {
                continue;
            };
            let changes: Vec<ChangeRow> = (change_edges.iter())
                .filter(|(s, _)| *s == session)
                .map(|(_, c)| c.clone())
                .collect();
            let old: Vec<(i64, String, Option<How>, serde_json::Value)> = (self.live_edges())
                .filter(|e| e.src == ses.id && e.relation == Relation::Produced)
                .filter_map(|e| {
                    let dst = self.nodes.get(&e.dst)?;
                    Some((
                        e.id,
                        dst.key.clone(),
                        e.extra["how"].as_str().and_then(How::parse),
                        e.extra.clone(),
                    ))
                })
                .collect();
            let made: BTreeSet<String> = (old.iter())
                .filter(|(_, _, how, _)| *how == Some(How::Made))
                .filter_map(|(_, key, _, _)| key.strip_prefix("commit:").map(str::to_owned))
                .collect();
            let want = crate::prov::produced(&changes, &commits, &made);
            for (id, key, how, _) in &old {
                let sha = key.strip_prefix("commit:").unwrap_or_default();
                if how.is_some_and(|h| h != How::Made && want.get(sha).map(|w| w.0) != Some(h)) {
                    self.expire_edge(*id, now);
                }
            }
            let evidence = Evidence {
                session: Some(session.clone()),
                ..Evidence::default()
            };
            for (sha, (how, paths)) in want.into_iter().take(crate::observe::COMMITS_MAX) {
                let key = format!("commit:{sha}");
                let was = (old.iter().find(|o| o.1 == key)).map(|o| &o.3);
                let mut edge = det_edge(&ses.key, &key, Relation::Produced, evidence.clone(), now);
                edge.trust = how.trust();
                edge.extra = crate::prov::edge_extra(how, &paths, was);
                self.upsert_edge(&edge, &mut sink);
            }
        }
    }

    fn parents_of_kind(&self, id: i64, kind: NodeKind) -> Vec<String> {
        (self.live_edges())
            .filter(|e| e.relation == Relation::Contains && e.dst == id)
            .filter_map(|e| self.nodes.get(&e.src))
            .filter(|n| n.live() && n.kind == kind)
            .map(|n| n.key.clone())
            .collect()
    }

    fn children(&self, id: i64, relation: Relation, kind: NodeKind) -> Vec<i64> {
        (self.live_edges())
            .filter(|e| e.relation == relation && e.src == id)
            .filter(|e| {
                self.nodes
                    .get(&e.dst)
                    .is_some_and(|n| n.live() && n.kind == kind)
            })
            .map(|e| e.dst)
            .collect()
    }

    fn score(node: &Node, terms: &[String]) -> u32 {
        let label = node.label.to_lowercase();
        let text = node.text.to_lowercase();
        let mut score = 0;
        for t in terms {
            let s =
                3 * u32::from(label.contains(t.as_str())) + u32::from(text.contains(t.as_str()));
            if s == 0 {
                return 0;
            }
            score += s;
        }
        score
    }

    /// The fallback when no node holds every term (KC6): any term counts.
    fn score_any(node: &Node, terms: &[String]) -> u32 {
        let label = node.label.to_lowercase();
        let text = node.text.to_lowercase();
        (terms.iter())
            .map(|t| {
                3 * u32::from(label.contains(t.as_str())) + u32::from(text.contains(t.as_str()))
            })
            .sum()
    }

    /// Live nodes by score (descending), then level, newest `observed_at`, key.
    /// `any`: when no node holds every term, rank by any term (`find` only; a name never).
    fn ranked(&self, text: &str, kinds: &[NodeKind], any: bool) -> Vec<(&Node, u32)> {
        let terms = terms(text);
        if terms.is_empty() {
            return Vec::new();
        }
        let scored = |score: fn(&Node, &[String]) -> u32| -> Vec<(&Node, u32)> {
            (self.nodes.values())
                .filter(|n| n.live() && (kinds.is_empty() || kinds.contains(&n.kind)))
                .filter(|n| kinds.contains(&NodeKind::File) || !hidden_file(n))
                .map(|n| (n, score(n, &terms)))
                .filter(|(_, s)| *s > 0)
                .collect()
        };
        // Every term first; when no node holds them all, any term (a question's words).
        let mut hits = scored(Self::score);
        if any && hits.is_empty() && terms.len() > 1 {
            hits = scored(Self::score_any);
        }
        hits.sort_by(|(a, sa), (b, sb)| {
            sb.cmp(sa)
                .then(a.level.cmp(&b.level))
                .then(b.observed_at.cmp(&a.observed_at))
                .then(a.key.cmp(&b.key))
        });
        hits
    }

    /// §5.3 name resolution: a live key, else one exact live label, else the top scored node
    /// when its score is at least twice the second's.
    fn resolve(&self, name: &str) -> std::result::Result<&Node, Vec<NodeRef>> {
        if let Some(n) = self.live(name) {
            return Ok(n);
        }
        if let Some(n) = path_keys(name).iter().find_map(|k| self.live(k)) {
            return Ok(n);
        }
        let mut exact: Vec<&Node> = (self.nodes.values())
            .filter(|n| n.live() && n.label == name)
            .collect();
        if exact.len() == 1 {
            return Ok(exact[0]);
        }
        if !exact.is_empty() {
            exact.sort_by(|a, b| a.level.cmp(&b.level).then(a.key.cmp(&b.key)));
            // One node at the lowest level is the concept the label names (KC6).
            if exact[1].level > exact[0].level {
                return Ok(exact[0]);
            }
            return Err(exact
                .iter()
                .take(AMBIGUOUS_MAX)
                .map(|n| NodeRef::of(n, 0.0))
                .collect());
        }
        if name.contains("::") {
            // T100-008: `StockStore::add_product`, as a key and a work record write it.
            if let Some(n) = self.live(&format!("sym:{name}")) {
                return Ok(n);
            }
            let tail = format!("::{name}#");
            let mut found: Vec<&Node> = (self.nodes.values())
                .filter(|n| n.live() && n.kind == NodeKind::Symbol)
                .filter(|n| format!("{}#", n.key).contains(&tail))
                .collect();
            found.sort_by(|a, b| a.key.cmp(&b.key));
            match found.as_slice() {
                [] => {}
                [one] => return Ok(one),
                many => {
                    return Err(many
                        .iter()
                        .take(AMBIGUOUS_MAX)
                        .map(|n| NodeRef::of(n, 0.0))
                        .collect());
                }
            }
        }
        if let Some(key) = commit_key(name) {
            let mut commits: Vec<&Node> = (self.nodes.values())
                .filter(|n| n.live() && n.key.starts_with(&key))
                .collect();
            commits.sort_by(|a, b| a.key.cmp(&b.key));
            match commits.as_slice() {
                [] => {}
                [one] => return Ok(one),
                many => {
                    return Err(many
                        .iter()
                        .take(AMBIGUOUS_MAX)
                        .map(|n| NodeRef::of(n, 0.0))
                        .collect());
                }
            }
        }
        let hits = self.ranked(name, &[], false);
        match hits.as_slice() {
            [] => Err(Vec::new()),
            [(top, _)] => Ok(top),
            [(top, s1), (_, s2), ..] if *s1 >= 2 * *s2 => Ok(top),
            _ => Err(hits
                .iter()
                .take(AMBIGUOUS_MAX)
                .map(|(n, s)| NodeRef::of(n, *s as f32))
                .collect()),
        }
    }

    /// CHATS-IN-ONTOLOGY.md §4.3, the reference `SqliteStore` is tested against: the chats whose
    /// changes (`Call touches File` with [`CHANGE_KEY`]) name a file, whose turns touch a symbol,
    /// that produced a commit or link a card; per chat the turns with their hunks and the
    /// `produced` commits that touch the subject's file (all of them for a card). Newest chat
    /// first; `now` and the hunks' `now` are left to the reader (they need the file).
    fn made(&self, subject: &Node, limit: u32) -> Made {
        type Turns = BTreeMap<u32, (String, BTreeSet<(u32, u32)>)>;
        let mut chats: BTreeMap<String, (Turns, Vec<MadeCommit>)> = BTreeMap::new();
        let session_of = |n: &Node, e: &Edge| {
            (e.evidence.session.clone()).or_else(|| n.evidence.session.clone())
        };
        let lines = |e: &Edge| e.evidence.start.map(|a| (a, e.evidence.end.unwrap_or(a)));
        for e in self.live_edges().filter(|e| e.dst == subject.id) {
            let Some(src) = self.nodes.get(&e.src).filter(|n| n.live()) else {
                continue;
            };
            match (subject.kind, src.kind, e.relation) {
                (NodeKind::File, NodeKind::Call, Relation::Touches)
                | (NodeKind::Symbol, NodeKind::Turn, Relation::Touches) => {
                    let kind = match (subject.kind, e.extra.get(CHANGE_KEY)) {
                        (NodeKind::Symbol, _) => "edited".to_owned(),
                        (_, Some(serde_json::Value::String(k))) => k.clone(),
                        _ => continue,
                    };
                    let (Some(session), Some(turn)) = (session_of(src, e), e.evidence.turn) else {
                        continue;
                    };
                    let turns = &mut chats.entry(session).or_default().0;
                    let entry = turns.entry(turn).or_insert((kind, BTreeSet::new()));
                    entry.1.extend(lines(e));
                }
                (NodeKind::Commit, NodeKind::Session, Relation::Produced) => {
                    let Some(how) = e.extra["how"].as_str().and_then(How::parse) else {
                        continue;
                    };
                    let Some(session) = src.key.strip_prefix("ses:") else {
                        continue;
                    };
                    (chats.entry(session.to_owned()).or_default().1).push(MadeCommit {
                        commit: NodeRef::of(subject, 0.0),
                        how,
                        partly: crate::prov::partly(&e.extra),
                    });
                }
                (NodeKind::Card, NodeKind::Session, Relation::Links) if e.counts() => {
                    if let Some(session) = src.key.strip_prefix("ses:") {
                        chats.entry(session.to_owned()).or_default();
                    }
                }
                _ => {}
            }
        }
        // The subject's file, for the commits that hold a chat's work on it.
        let file = match subject.kind {
            NodeKind::File => Some(subject.id),
            NodeKind::Symbol => (subject.evidence.path.as_ref())
                .and_then(|p| self.live(&format!("file:{p}")))
                .map(|n| n.id),
            _ => None,
        };
        let touches_file = |commit: i64| {
            file.is_some_and(|f| {
                self.live_edges()
                    .any(|e| e.src == commit && e.dst == f && e.relation == Relation::Touches)
            })
        };
        let mut out: Vec<(u64, MadeIn)> = Vec::new();
        for (session, (turns, mut commits)) in chats {
            let Some(ses) = self.live(&format!("ses:{session}")) else {
                continue;
            };
            if subject.kind != NodeKind::Commit {
                for e in self.live_edges() {
                    if e.src != ses.id || e.relation != Relation::Produced {
                        continue;
                    }
                    let (Some(commit), Some(how)) = (
                        self.nodes.get(&e.dst).filter(|n| n.live()),
                        e.extra["how"].as_str().and_then(How::parse),
                    ) else {
                        continue;
                    };
                    if subject.kind == NodeKind::Card || touches_file(commit.id) {
                        commits.push(MadeCommit {
                            commit: NodeRef::of(commit, 0.0),
                            how,
                            partly: crate::prov::partly(&e.extra),
                        });
                    }
                }
            }
            let turns = (turns.into_iter())
                .map(|(turn, (kind, hunks))| MadeTurn {
                    turn,
                    kind,
                    hunks: (hunks.into_iter())
                        .map(|(start, end)| MadeHunk {
                            start,
                            end,
                            now: None,
                            changed_since: false,
                        })
                        .collect(),
                })
                .collect();
            let day = chrono::DateTime::from_timestamp(ses.valid_from as i64, 0)
                .unwrap_or_default()
                .format("%Y-%m-%d")
                .to_string();
            out.push((
                ses.valid_from,
                MadeIn {
                    session: NodeRef::of(ses, 0.0),
                    day,
                    turns,
                    commits,
                    change: None,
                    unknown: None,
                },
            ));
        }
        out.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.session.key.cmp(&b.1.session.key)));
        let more = out.len().saturating_sub(limit.max(1) as usize) as u32;
        let chats: Vec<MadeIn> = (out.into_iter())
            .take(limit.max(1) as usize)
            .map(|(_, c)| c)
            .collect();
        Made {
            more,
            subject: NodeRef::of(subject, 0.0),
            unknown: chats
                .is_empty()
                .then(|| crate::types::unknown::NO_CHAT.to_owned()),
            chats,
            now: None,
        }
    }

    /// §9.4 step 2, the reference: delete every row of `session` (its nodes by evidence and by
    /// key, every edge whose evidence names it or that touches a deleted node), the model-made
    /// nodes left with no `supports`/`groups` edge, the bookkeeping; a note that pointed into
    /// the chat stays and is counted as unlinked; the tombstone is left.
    fn forget_session(&mut self, session: &str, tombstone: bool) -> Forgotten {
        let prefixes = ["turn:", "call:", "verdict:", "msg:"].map(|p| format!("{p}{session}/"));
        let own = |n: &Node| {
            n.evidence.session.as_deref() == Some(session)
                || n.key == format!("ses:{session}")
                || prefixes.iter().any(|p| n.key.starts_with(p))
        };
        let nodes: HashSet<i64> = (self.nodes.values())
            .filter(|n| own(n))
            .map(|n| n.id)
            .collect();
        let edges: HashSet<i64> = (self.edges.values())
            .filter(|(e, _)| e.evidence.session.as_deref() == Some(session))
            .map(|(e, _)| e.id)
            .collect();
        let out = self.delete(nodes, &edges);
        self.sessions.remove(session);
        self.forms.remove(session);
        self.budget.remove(session);
        if tombstone {
            self.forgotten.insert(forgotten_sha(session));
        }
        out
    }

    /// The reference of `Store::drop_turns` (REWIND.md §6.4).
    fn drop_turns(&mut self, gone: &Dropped<'_>) -> u64 {
        let nodes: HashSet<i64> = (self.nodes.values())
            .filter(|n| gone.node(n))
            .map(|n| n.id)
            .collect();
        let edges: HashSet<i64> = (self.edges.values())
            .filter(|(e, _)| gone.edge(e))
            .map(|(e, _)| e.id)
            .collect();
        let out = self.delete(nodes, &edges);
        for n in self.nodes.values_mut().filter(|n| Dropped::is_note(n)) {
            if n.evidence.session.as_deref() == Some(gone.session)
                && n.evidence.turn.is_some_and(|t| gone.turns.contains(&t))
            {
                n.evidence.turn = None;
            }
        }
        let cards: Vec<i64> = (self.edges.values())
            .filter(|(e, _)| gone.unlinks(e))
            .map(|(e, _)| e.id)
            .collect();
        for id in cards {
            let (e, _) = self.edges.get_mut(&id).expect("listed above");
            let was = (e.src, e.dst, e.relation, e.evidence.identity());
            e.evidence.turn = None;
            let now = (e.src, e.dst, e.relation, e.evidence.identity());
            self.edge_ids.remove(&was);
            if let Some(same) = self.edge_ids.insert(now, id) {
                self.edges.remove(&same);
            }
        }
        out.nodes + out.edges
    }

    /// Delete `nodes`, the edges `own` and every edge that ends at one of the nodes; a
    /// model-named node that loses its last evidence goes with them (`SqliteStore`'s rule).
    fn delete(&mut self, mut nodes: HashSet<i64>, own: &HashSet<i64>) -> Forgotten {
        let edge_gone = |e: &Edge, nodes: &HashSet<i64>| {
            own.contains(&e.id) || nodes.contains(&e.src) || nodes.contains(&e.dst)
        };
        let mut touched: HashSet<i64> = HashSet::new();
        for (e, _) in self.edges.values().filter(|(e, _)| edge_gone(e, &nodes)) {
            touched.extend([e.src, e.dst]);
        }
        let keeps_evidence = |id: i64, nodes: &HashSet<i64>| {
            self.edges.values().any(|(e, _)| {
                let evidence = matches!(self.nodes[&id].kind, NodeKind::Span | NodeKind::Message);
                (e.src == id && matches!(e.relation, Relation::Supports | Relation::Groups)
                    || evidence && e.dst == id && e.relation == Relation::Supports)
                    && !edge_gone(e, nodes)
            })
        };
        let orphans: Vec<i64> = (touched.iter())
            .filter(|id| !nodes.contains(id))
            .filter(|id| {
                self.nodes
                    .get(id)
                    .is_some_and(|n| n.origin == Origin::Model)
            })
            .filter(|id| !keeps_evidence(**id, &nodes))
            .copied()
            .collect();
        nodes.extend(orphans);
        let notes_unlinked = (touched.iter())
            .filter(|id| !nodes.contains(id))
            .filter(|id| {
                self.nodes.get(id).is_some_and(|n| {
                    n.kind == NodeKind::MemoryEntry && n.key.starts_with("mem:note/")
                })
            })
            .count() as u64;
        let edges: HashSet<i64> = (self.edges.iter())
            .filter(|(_, (e, _))| edge_gone(e, &nodes))
            .map(|(id, _)| *id)
            .collect();
        let keys: HashSet<String> = nodes.iter().map(|id| self.nodes[id].key.clone()).collect();
        self.refs.retain(|r| !keys.contains(&r.src_key));
        self.nodes.retain(|id, _| !nodes.contains(id));
        self.by_key.retain(|_, id| !nodes.contains(id));
        self.edges.retain(|id, _| !edges.contains(id));
        let kept = &self.edges;
        self.edge_ids.retain(|_, id| kept.contains_key(id));
        Forgotten {
            nodes: nodes.len() as u64,
            edges: edges.len() as u64,
            notes_unlinked,
        }
    }

    fn not_resolved(name: &str, candidates: Vec<NodeRef>) -> Answer {
        if candidates.is_empty() {
            Answer::NotFound {
                name: name.to_owned(),
            }
        } else {
            Answer::Ambiguous {
                name: name.to_owned(),
                candidates,
            }
        }
    }

    fn open(&self, node: &Node, limit: u32) -> Opened {
        let mut groups: BTreeMap<(Relation, bool, Option<NodeKind>), Vec<i64>> = BTreeMap::new();
        let mut notes: Vec<NodeRef> = Vec::new();
        let mut whys: HashMap<(Relation, bool, i64), String> = HashMap::new();
        for e in self.edges_of(node.id) {
            if hidden(&e, Some(&node.key)) {
                continue;
            }
            let outgoing = e.src == node.id;
            let other = if outgoing { e.dst } else { e.src };
            let other = &self.nodes[&other];
            if !other.live() {
                continue;
            }
            if let Some(why) = why_of(&e) {
                whys.insert((e.relation, outgoing, other.id), why);
            }
            groups
                .entry(group_of(e.relation, outgoing, other.kind))
                .or_default()
                .push(other.id);
            if matches!(e.relation, Relation::Supports | Relation::Groups)
                && other.origin == Origin::Model
                && !notes.iter().any(|n| n.id == other.id)
            {
                notes.push(NodeRef::of(other, 0.0));
            }
        }
        let parents: Vec<NodeRef> = groups
            .get(&(Relation::Contains, false, None))
            .into_iter()
            .flatten()
            .map(|id| NodeRef::of(&self.nodes[id], 0.0))
            .collect();
        let mut groups: Vec<Group> = groups
            .into_iter()
            .map(|((relation, outgoing, kind), mut ids)| {
                ids.sort();
                ids.dedup();
                let mut nodes: Vec<(usize, &Node)> = ids
                    .iter()
                    .map(|id| (self.degree(*id), &self.nodes[id]))
                    .collect();
                nodes.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.key.cmp(&b.1.key)));
                Group {
                    relation,
                    outgoing,
                    kind,
                    total: nodes.len() as u32,
                    nodes: nodes
                        .into_iter()
                        .take(limit as usize)
                        .map(|(d, n)| NodeRef {
                            why: whys.remove(&(relation, outgoing, n.id)),
                            ..NodeRef::of(n, d as f32)
                        })
                        .collect(),
                }
            })
            .collect();
        sort_groups(node.kind, &mut groups);
        let mut evidence: Vec<Evidence> = Vec::new();
        let candidates = std::iter::once(&node.evidence).chain(
            groups
                .iter()
                .flat_map(|g| g.nodes.iter().map(|n| &n.evidence)),
        );
        for ev in candidates {
            if ev.path.is_some() && !evidence.contains(ev) && evidence.len() < 5 {
                evidence.push(ev.clone());
            }
        }
        Opened {
            node: node.clone(),
            parents,
            groups,
            evidence,
            notes,
            commits: Vec::new(),
            changed: self.changed(node, limit),
            team: Default::default(),
            records: Vec::new(),
        }
    }

    /// The reference of a chat's [`Opened::changed`] (this store has no "changed" group: the
    /// files are taken as `SqliteStore` orders and cuts its own).
    fn changed(&self, ses: &Node, limit: u32) -> Vec<ChatChange> {
        let Some(sid) = ses.key.strip_prefix("ses:") else {
            return Vec::new();
        };
        let live =
            |id: i64, kind: NodeKind| (self.nodes.get(&id)).filter(|n| n.live() && n.kind == kind);
        let changes: Vec<&Edge> = (self.live_edges())
            .filter(|e| e.relation == Relation::Touches && e.extra.get(CHANGE_KEY).is_some())
            .filter(|e| e.evidence.session.as_deref() == Some(sid))
            .filter(|e| live(e.src, NodeKind::Call).is_some())
            .collect();
        let ids: BTreeSet<i64> = changes.iter().map(|e| e.dst).collect();
        let mut files: Vec<(usize, &Node)> = (ids.into_iter())
            .filter_map(|id| Some((self.degree(id), live(id, NodeKind::File)?)))
            .collect();
        files.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.key.cmp(&b.1.key)));
        let files: Vec<NodeRef> = (files.into_iter().take(limit as usize))
            .map(|(d, n)| NodeRef::of(n, d as f32))
            .collect();
        crate::query::changed(&files, changes.into_iter())
    }

    /// Undirected BFS over live edges, neighbours in edge-id order.
    fn path(&self, from: i64, to: i64) -> Option<Vec<(i64, Relation, bool)>> {
        let mut prev: HashMap<i64, (i64, Relation, bool)> = HashMap::new();
        let mut depth: HashMap<i64, usize> = HashMap::from([(from, 0)]);
        let mut queue = VecDeque::from([from]);
        while let Some(at) = queue.pop_front() {
            if at == to {
                break;
            }
            if depth[&at] == PATH_DEPTH {
                continue;
            }
            for e in self.edges_of(at).into_iter().filter(|e| !hidden(e, None)) {
                let (next, forward) = if e.src == at {
                    (e.dst, true)
                } else {
                    (e.src, false)
                };
                if depth.contains_key(&next) || !self.nodes[&next].live() {
                    continue;
                }
                depth.insert(next, depth[&at] + 1);
                prev.insert(next, (at, e.relation, forward));
                queue.push_back(next);
            }
        }
        if !depth.contains_key(&to) {
            return None;
        }
        let mut hops = Vec::new();
        let mut at = to;
        while at != from {
            let (before, relation, forward) = prev[&at];
            hops.push((at, relation, forward));
            at = before;
        }
        hops.reverse();
        Some(hops)
    }

    fn recent(&self, start: i64, limit: u32) -> Vec<NodeRef> {
        let mut seen: HashSet<i64> = HashSet::from([start]);
        let mut frontier = vec![start];
        for _ in 0..2 {
            let mut next = Vec::new();
            for at in frontier {
                for e in self.edges_of(at).into_iter().filter(|e| !hidden(e, None)) {
                    let other = if e.src == at { e.dst } else { e.src };
                    if seen.insert(other) {
                        next.push(other);
                    }
                }
            }
            frontier = next;
        }
        let kinds = [
            NodeKind::Turn,
            NodeKind::Call,
            NodeKind::Verdict,
            NodeKind::Decision,
            NodeKind::Problem,
        ];
        let mut items: Vec<&Node> = (seen.iter())
            .filter(|id| **id != start)
            .map(|id| &self.nodes[id])
            .filter(|n| kinds.contains(&n.kind))
            .collect();
        items.sort_by(|a, b| b.valid_from.cmp(&a.valid_from).then(a.key.cmp(&b.key)));
        items
            .into_iter()
            .take(limit as usize)
            .map(|n| NodeRef::of(n, 0.0))
            .collect()
    }
}

fn edge_key(e: &Edge) -> EdgeKey {
    (e.src, e.dst, e.relation, e.evidence.identity())
}

fn det_edge(src: &str, dst: &str, relation: Relation, evidence: Evidence, now: u64) -> NewEdge {
    NewEdge {
        src_key: src.to_owned(),
        dst_key: dst.to_owned(),
        relation,
        origin: Origin::Det,
        source: "derive".into(),
        confidence: 1.0,
        evidence,
        valid_from: now,
        trust: crate::Trust::Structural,
        author: None,
        packet: None,
        extra: serde_json::json!({}),
    }
}

/// A binary or generated `File`, kept out of `find` unless files are asked for (A-K5).
fn hidden_file(n: &Node) -> bool {
    let flag = |k: &str| n.extra.get(k).and_then(serde_json::Value::as_bool) == Some(true);
    n.kind == NodeKind::File && (flag("binary") || flag("generated"))
}

fn limit(limit: Option<u32>, default: u32) -> u32 {
    limit.unwrap_or(default).clamp(1, MAX_LIMIT)
}

impl Store for MemStore {
    fn path(&self) -> Option<&Path> {
        None
    }

    fn files_under(&self, dir: &str) -> Result<Vec<(String, u64)>> {
        Ok((self.lock().files.values())
            .filter(|f| crate::folder::below(&f.path, dir))
            .map(|f| (f.path.clone(), f.bytes))
            .collect())
    }

    fn folder_facts(
        &self,
        dir: &str,
        deadline: std::time::Instant,
    ) -> Result<Option<crate::folder::FolderFacts>> {
        use crate::folder::{Collected, below, is_heading_of, pick_documents};
        if std::time::Instant::now() >= deadline {
            return Ok(None);
        }
        let s = self.lock();
        let mut live: Vec<&Node> = s.nodes.values().filter(|n| n.live()).collect();
        live.sort_by(|a, b| a.key.cmp(&b.key));
        let of = |kind: NodeKind, prefix: &'static str| {
            (live.iter().copied()).filter(move |n| {
                n.kind == kind && n.key.strip_prefix(prefix).is_some_and(|p| below(p, dir))
            })
        };
        let mut got = Collected::default();
        for n in of(NodeKind::File, "file:") {
            let edges = s.edges_of(n.id);
            got.file(n.id, edges.len() as u64);
            for e in edges {
                if e.dst == n.id && e.relation == Relation::Touches {
                    let chat = e.evidence.session.is_some();
                    let changed = e.extra.get(CHANGE_KEY).is_some();
                    got.touched(e.src, e.valid_from, chat, changed);
                }
            }
        }
        let documents = pick_documents(
            of(NodeKind::Document, "doc:")
                .filter_map(|n| Some((n.evidence.path.clone()?, n.label.clone())))
                .collect(),
        );
        let mut headings = Vec::new();
        for (path, title) in documents {
            let mut of_doc: Vec<&Node> = (live.iter().copied())
                .filter(|n| is_heading_of(n, &path, &title))
                .collect();
            of_doc.sort_by_key(|n| n.evidence.start);
            headings.extend(
                of_doc
                    .into_iter()
                    .take(crate::folder::PER_DOCUMENT)
                    .cloned(),
            );
        }
        headings.truncate(crate::folder::HEADINGS);
        let node = |id: i64| Ok(s.nodes.get(&id).filter(|n| n.live()).cloned());
        let packages = (live.iter())
            .filter(|n| n.kind == NodeKind::Package)
            .filter(|n| (n.key.strip_prefix("pkg:")).is_some_and(|p| p == dir || below(p, dir)))
            .take(crate::folder::PACKAGES)
            .map(|n| (*n).clone())
            .collect();
        got.facts(packages, headings, node).map(Some)
    }

    fn stats(&self) -> Result<Stats> {
        let s = self.lock();
        let live: Vec<&Node> = s.nodes.values().filter(|n| n.live()).collect();
        Ok(Stats {
            nodes: live.len() as u64,
            edges: s.live_edges().count() as u64,
            files: s.files.len() as u64,
            sessions: live.iter().filter(|n| n.kind == NodeKind::Session).count() as u64,
            model_nodes: live.iter().filter(|n| n.origin == Origin::Model).count() as u64,
            last_build_at: s.last_build_at,
            bytes_on_disk: 0,
        })
    }

    fn apply(&self, mut batch: Batch, now: u64) -> Result<Applied> {
        let mut s = self.lock();
        let s = &mut *s;
        let mut a = Applied::default();
        let gone: BTreeSet<String> = (crate::store::sessions_of(&batch).into_iter())
            .filter(|id| s.forgotten.contains(&forgotten_sha(id)))
            .collect();
        a.rejected_items += crate::store::drop_forgotten(&mut batch, &gone);
        let empty_nodes = HashSet::new();
        let empty_edges = HashSet::new();
        for path in &batch.gone_files {
            a.expired += s.expire_file(path, &empty_nodes, &empty_edges, now);
            s.files.remove(path);
            let srcs = src_keys_of(s, path);
            s.refs.retain(|r| !srcs.contains(&r.src_key));
        }
        let keep_nodes: HashSet<&str> = batch.nodes.iter().map(|n| n.key.as_str()).collect();
        let keep_edges: HashSet<EdgeKey> = batch
            .edges
            .iter()
            .filter_map(|e| s.new_edge_key(e))
            .collect();
        for f in &batch.replaces_files {
            let srcs = src_keys_of(s, &f.path);
            s.refs.retain(|r| !srcs.contains(&r.src_key));
            a.expired += s.expire_file(&f.path, &keep_nodes, &keep_edges, now);
            s.files.insert(f.path.clone(), f.clone());
        }
        let mut names: BTreeSet<String> = BTreeSet::new();
        for key in &batch.expire {
            if let Some(id) = s.live(key).map(|n| n.id) {
                if s.nodes[&id].kind == NodeKind::Symbol {
                    names.insert(s.nodes[&id].label.clone());
                }
                a.expired += s.expire_node(id, now);
            }
        }
        for n in &batch.nodes {
            if n.origin == Origin::Model && !n.kind.model_may_create() {
                a.rejected_items += 1;
                continue;
            }
            let rejected = |id: &i64| s.nodes[id].extra["rejected"] == serde_json::json!(true);
            if n.origin == Origin::Model && s.by_key.get(&n.key).is_some_and(rejected) {
                a.rejected_items += 1;
                continue;
            }
            if let Some(id) = s.by_key.get(&n.key).copied() {
                let node = s.nodes.get_mut(&id).expect("indexed node");
                let was_live = node.live();
                *node = Node {
                    id,
                    key: n.key.clone(),
                    kind: n.kind,
                    level: n.kind.level(),
                    label: n.label.clone(),
                    text: n.text.clone(),
                    origin: n.origin,
                    source: n.source.clone(),
                    confidence: n.confidence,
                    evidence: n.evidence.clone(),
                    valid_from: if was_live {
                        node.valid_from
                    } else {
                        n.valid_from
                    },
                    valid_to: None,
                    observed_at: now,
                    expired_at: None,
                    extra: n.extra.clone(),
                    first_seen_at: node.first_seen_at,
                    added_session: node.added_session.clone(),
                    trust: n.trust.capped(n.origin),
                    author: n.author.clone(),
                    packet: n.packet.clone(),
                };
                if !was_live && n.kind == NodeKind::Symbol {
                    names.insert(n.label.clone());
                }
                a.updated += 1;
            } else {
                s.next_node += 1;
                let id = s.next_node;
                s.nodes.insert(
                    id,
                    Node {
                        id,
                        key: n.key.clone(),
                        kind: n.kind,
                        level: n.kind.level(),
                        label: n.label.clone(),
                        text: n.text.clone(),
                        origin: n.origin,
                        source: n.source.clone(),
                        confidence: n.confidence,
                        evidence: n.evidence.clone(),
                        valid_from: n.valid_from,
                        valid_to: None,
                        observed_at: now,
                        expired_at: None,
                        extra: n.extra.clone(),
                        first_seen_at: now,
                        added_session: batch.session.clone().or(n.evidence.session.clone()),
                        trust: n.trust.capped(n.origin),
                        author: n.author.clone(),
                        packet: n.packet.clone(),
                    },
                );
                if a.added.len() < crate::types::ADDED_MAX {
                    a.added.push(n.key.clone());
                }
                s.by_key.insert(n.key.clone(), id);
                if n.kind == NodeKind::Symbol {
                    names.insert(n.label.clone());
                }
                a.inserted += 1;
            }
        }
        for e in &batch.edges {
            let refused = e.origin == Origin::Model && !e.relation.model_may_create();
            if refused || !s.upsert_edge(e, &mut a) {
                a.rejected_items += 1;
            }
        }
        for r in &batch.refs {
            names.insert(r.name.clone());
            let same = |x: &UnresolvedRef| {
                x.src_key == r.src_key
                    && x.name == r.name
                    && x.relation == r.relation
                    && x.start == r.start
            };
            if !s.refs.iter().any(same) {
                s.refs.push(r.clone());
            }
        }
        let pending: Vec<UnresolvedRef> = s
            .refs
            .iter()
            .filter(|r| names.contains(&r.name))
            .cloned()
            .collect();
        for r in &pending {
            a.resolved_refs += u64::from(s.resolve_ref(r, now));
        }
        for d in &batch.derive {
            match d {
                Derive::About {
                    session,
                    turn,
                    paths,
                } => s.derive_about(session, *turn, paths, now),
                Derive::DocAreas => s.derive_doc_areas(now),
                Derive::Change {
                    session,
                    turn,
                    seq,
                    path,
                    hunks,
                } => s.derive_change((session, *turn, *seq), path, hunks, now),
                Derive::Produced { session } => s.derive_produced(session.as_deref(), now),
            }
        }
        for f in &batch.seen_files {
            s.files.insert(f.path.clone(), f.clone());
        }
        if !(batch.replaces_files.is_empty()
            && batch.seen_files.is_empty()
            && batch.gone_files.is_empty())
        {
            s.last_build_at = Some(now);
        }
        Ok(a)
    }

    fn files(&self) -> Result<Vec<FileSeen>> {
        Ok(self.lock().files.values().cloned().collect())
    }

    fn expire_path(&self, path: &str, now: u64) -> Result<u64> {
        let mut s = self.lock();
        s.files.remove(path);
        Ok(s.expire_file(path, &HashSet::new(), &HashSet::new(), now))
    }

    fn node(&self, key: &str) -> Result<Option<Node>> {
        let s = self.lock();
        Ok(s.by_key.get(key).and_then(|id| s.nodes.get(id)).cloned())
    }

    fn node_by_id(&self, id: i64) -> Result<Option<Node>> {
        Ok(self.lock().nodes.get(&id).cloned())
    }

    fn labelled(&self, label: &str, limit: usize) -> Result<Vec<Node>> {
        let s = self.lock();
        let mut found: Vec<&Node> = (s.nodes.values())
            .filter(|n| n.live() && n.label == label)
            .collect();
        found.sort_by(|a, b| a.level.cmp(&b.level).then(a.key.cmp(&b.key)));
        Ok(found.into_iter().take(limit).cloned().collect())
    }

    fn edges_of(&self, id: i64) -> Result<Vec<Edge>> {
        Ok(self.lock().edges_of(id))
    }

    fn answer(&self, q: &Query, _seeds: &Seeds) -> Result<Answer> {
        let s = self.lock();
        let mut answer = match q {
            Query::More {
                name,
                relation,
                outgoing,
                kind,
                offset,
                limit,
            } => match s.resolve(name) {
                Ok(node) => Answer::More(more_of(
                    s.open(node, u32::MAX),
                    *relation,
                    *outgoing,
                    *kind,
                    *offset,
                    *limit,
                )),
                Err(c) => Inner::not_resolved(name, c),
            },
            Query::Open { name, limit: l } => match s.resolve(name) {
                Ok(node) => Answer::Opened(s.open(node, limit(*l, GROUP_LIMIT))),
                Err(c) => Inner::not_resolved(name, c),
            },
            Query::Find {
                text,
                kinds,
                limit: l,
                ..
            } => {
                let hits = s.ranked(text, kinds, true);
                Answer::Found(Found {
                    text: text.clone(),
                    hits: hits
                        .iter()
                        .take(limit(*l, DEFAULT_LIMIT) as usize)
                        .map(|(n, sc)| NodeRef::of(n, *sc as f32))
                        .collect(),
                    searched: s.nodes.values().filter(|n| n.live()).count() as u64,
                    chats: Vec::new(),
                })
            }
            Query::Path { from, to } => match (s.resolve(from), s.resolve(to)) {
                (Err(c), _) => Inner::not_resolved(from, c),
                (_, Err(c)) => Inner::not_resolved(to, c),
                (Ok(a), Ok(b)) => match s.path(a.id, b.id) {
                    Some(hops) => Answer::Path(PathAnswer {
                        from: NodeRef::of(a, 0.0),
                        to: NodeRef::of(b, 0.0),
                        hops: hops
                            .into_iter()
                            .map(|(id, r, f)| (NodeRef::of(&s.nodes[&id], 0.0), r, f))
                            .collect(),
                    }),
                    None => Answer::NotFound {
                        name: format!("{from} -> {to}"),
                    },
                },
            },
            Query::Recent { name, limit: l } => match s.resolve(name) {
                Ok(node) => {
                    // CH3: the chats that changed it come first (the model's "which chat made this").
                    let made = match node.kind {
                        NodeKind::File | NodeKind::Symbol | NodeKind::Commit | NodeKind::Card => {
                            Some(s.made(node, RECENT_CHATS))
                        }
                        _ => None,
                    };
                    Answer::Recent(Recent {
                        name: name.clone(),
                        items: s.recent(node.id, limit(*l, DEFAULT_LIMIT)),
                        chats_more: made.as_ref().map_or(0, |m| m.more),
                        chats: made.map(|m| m.chats).unwrap_or_default(),
                    })
                }
                Err(c) => Inner::not_resolved(name, c),
            },
            Query::Made { name, limit: l } => match s.resolve(name) {
                Ok(node) => Answer::Made(s.made(node, l.unwrap_or(MADE_LIMIT))),
                Err(c) => Inner::not_resolved(name, c),
            },
        };
        disambiguate(&mut answer);
        Ok(answer)
    }

    fn overview(&self) -> Result<Overview> {
        let s = self.lock();
        let nodes: Vec<(i64, String, NodeKind, String)> = (s.nodes.values())
            .filter(|n| n.live())
            .map(|n| (n.id, n.key.clone(), n.kind, n.label.clone()))
            .collect();
        let edges: Vec<(i64, i64, Relation)> =
            s.live_edges().map(|e| (e.src, e.dst, e.relation)).collect();
        Ok(overview_of(&nodes, &edges))
    }

    fn map_facts(&self) -> Result<MapFacts> {
        let s = self.lock();
        let live = |kind: NodeKind| -> Vec<&Node> {
            s.nodes
                .values()
                .filter(|n| n.live() && n.kind == kind)
                .collect()
        };
        let item = |n: &Node| Labelled {
            key: n.key.clone(),
            label: n.label.clone(),
        };
        let mut packages: Vec<PackageFact> = live(NodeKind::Package)
            .into_iter()
            .map(|p| {
                let modules = s.children(p.id, Relation::Contains, NodeKind::Module);
                let symbols = (modules.iter())
                    .flat_map(|m| s.children(*m, Relation::Contains, NodeKind::File))
                    .map(|f| s.children(f, Relation::Defines, NodeKind::Symbol).len() as u64)
                    .sum();
                PackageFact {
                    item: item(p),
                    modules: modules.len() as u64,
                    symbols,
                }
            })
            .collect();
        packages.sort_by(|a, b| b.symbols.cmp(&a.symbols).then(a.item.key.cmp(&b.item.key)));
        let mut doc_areas: Vec<DocAreaFact> = live(NodeKind::DocArea)
            .into_iter()
            .map(|d| DocAreaFact {
                item: item(d),
                documents: s
                    .children(d.id, Relation::Contains, NodeKind::Document)
                    .len() as u64,
            })
            .collect();
        doc_areas.sort_by(|a, b| {
            b.documents
                .cmp(&a.documents)
                .then(a.item.key.cmp(&b.item.key))
        });
        let sessions = live(NodeKind::Session);
        let session_ids: HashSet<i64> = sessions.iter().map(|n| n.id).collect();
        let mut about: BTreeMap<i64, u64> = BTreeMap::new();
        for e in s.live_edges() {
            if e.relation == Relation::About
                && session_ids.contains(&e.src)
                && s.nodes[&e.dst].kind == NodeKind::Package
            {
                *about.entry(e.dst).or_default() += 1;
            }
        }
        let mut most: Vec<(u64, &Node)> = about
            .into_iter()
            .map(|(id, c)| (c, &s.nodes[&id]))
            .collect();
        most.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.key.cmp(&b.1.key)));
        let mut topics: Vec<(usize, &Node)> = live(NodeKind::Topic)
            .into_iter()
            .filter(|t| t.origin == Origin::Model)
            .map(|t| {
                (
                    s.live_edges()
                        .filter(|e| e.src == t.id && e.relation == Relation::Groups)
                        .count(),
                    t,
                )
            })
            .collect();
        topics.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.key.cmp(&b.1.key)));
        Ok(MapFacts {
            packages,
            doc_areas,
            sessions: sessions.len() as u64,
            last_session_at: sessions.iter().map(|n| n.valid_from).max(),
            most_about: most.into_iter().take(3).map(|(_, n)| item(n)).collect(),
            topics: topics.into_iter().map(|(_, n)| item(n)).collect(),
            decisions: live(NodeKind::Decision)
                .iter()
                .filter(|n| n.origin == Origin::Model)
                .count() as u64,
            examples: 0,
        }
        .grouped())
    }

    fn session_seen(&self, session: &str) -> Result<Option<(u32, u32)>> {
        Ok(self.lock().sessions.get(session).copied())
    }

    fn mark_session(&self, session: &str, turns: u32, trace_records: u32, _now: u64) -> Result<()> {
        self.lock()
            .sessions
            .insert(session.to_owned(), (turns, trace_records));
        Ok(())
    }

    fn budget_used(&self, session: &str) -> Result<(u64, u32)> {
        Ok(self.lock().budget.get(session).copied().unwrap_or_default())
    }

    fn add_budget(&self, session: &str, tokens: u64) -> Result<()> {
        let mut s = self.lock();
        let used = s.budget.entry(session.to_owned()).or_default();
        used.0 += tokens;
        used.1 += 1;
        Ok(())
    }

    fn reject(&self, id: i64, now: u64) -> Result<bool> {
        let mut s = self.lock();
        if !s
            .nodes
            .get(&id)
            .is_some_and(|n| n.live() && n.origin == Origin::Model)
        {
            return Ok(false);
        }
        s.expire_node(id, now);
        // T49-005: the mark is the rejection itself, never `origin = user` (the person's).
        s.nodes.get_mut(&id).expect("checked").extra["rejected"] = serde_json::json!(true);
        Ok(true)
    }

    fn unlink(&self, id: i64, now: u64) -> Result<bool> {
        let mut s = self.lock();
        let live = (s.edges.get(&id)).is_some_and(|(e, _)| e.valid_to.is_none());
        s.expire_edge(id, now);
        Ok(live)
    }

    fn clear(&self, all: bool) -> Result<()> {
        let mut s = self.lock();
        let s = &mut *s;
        let dropped: HashSet<i64> = (s.nodes.values())
            .filter(|n| all || n.origin == Origin::Det)
            .map(|n| n.id)
            .collect();
        s.nodes.retain(|id, _| !dropped.contains(id));
        s.by_key.retain(|_, id| !dropped.contains(id));
        s.edges.retain(|_, (e, _)| {
            !(all
                || e.origin == Origin::Det
                || dropped.contains(&e.src)
                || dropped.contains(&e.dst))
        });
        let edges = &s.edges;
        s.edge_ids.retain(|_, id| edges.contains_key(id));
        s.refs.clear();
        s.files.clear();
        s.sessions.clear();
        s.forms.clear();
        if all {
            s.budget.clear();
        }
        s.last_build_at = None;
        Ok(())
    }

    fn expired_before(&self, before: u64) -> Result<u64> {
        let s = self.lock();
        let (nodes, edges) = s.purged(before, u64::MAX);
        Ok((nodes.len() + edges.len()) as u64)
    }

    fn purge_expired(&self, before: u64, limit: u64) -> Result<u64> {
        let mut s = self.lock();
        let s = &mut *s;
        let (nodes, edges) = s.purged(before, limit);
        let keys: HashSet<String> = nodes.iter().map(|id| s.nodes[id].key.clone()).collect();
        s.refs.retain(|r| !keys.contains(&r.src_key));
        s.nodes.retain(|id, _| !nodes.contains(id));
        s.by_key.retain(|_, id| !nodes.contains(id));
        s.edges.retain(|id, _| !edges.contains(id));
        let kept = &s.edges;
        s.edge_ids.retain(|_, id| kept.contains_key(id));
        Ok((nodes.len() + edges.len()) as u64)
    }

    fn expire_packet(&self, packet: &str, now: u64) -> Result<u64> {
        let mut s = self.lock();
        let of = |p: &Option<String>| p.as_deref() == Some(packet);
        let edges: Vec<i64> = (s.live_edges())
            .filter(|e| of(&e.packet))
            .map(|e| e.id)
            .collect();
        let nodes: Vec<i64> = (s.nodes.values())
            .filter(|n| n.live() && of(&n.packet))
            .map(|n| n.id)
            .collect();
        let mut count = edges.len() as u64;
        edges.into_iter().for_each(|e| s.expire_edge(e, now));
        for id in nodes {
            count += s.expire_node(id, now);
        }
        Ok(count)
    }

    fn card_links(&self, card_key: &str) -> Result<Vec<Edge>> {
        let s = self.lock();
        let Some(card) = s.live(card_key).map(|n| n.id) else {
            return Ok(Vec::new());
        };
        Ok(s.live_edges()
            .filter(|e| e.dst == card && e.relation == Relation::Links)
            .cloned()
            .collect())
    }

    fn guessed(&self) -> Result<Vec<crate::prov::Guess>> {
        let s = self.lock();
        let mut out: Vec<crate::prov::Guess> = (s.live_edges())
            .filter(|e| e.relation == Relation::Produced && e.trust == crate::Trust::Proposed)
            .filter_map(|e| {
                let ses = s.nodes.get(&e.src).filter(|n| n.live())?;
                let commit = s.nodes.get(&e.dst).filter(|n| n.live())?;
                crate::prov::Guess::of(&ses.key, &commit.key, commit.valid_from, &e.extra)
            })
            .collect();
        crate::prov::Guess::sort(&mut out);
        Ok(out)
    }

    fn made(&self, name: &str, limit: u32) -> Result<Made> {
        let s = self.lock();
        match s.resolve(name) {
            Ok(node) => Ok(s.made(node, limit)),
            Err(c) if c.is_empty() => Err(KnowledgeError::Invalid(format!("not found: {name}"))),
            Err(_) => Err(KnowledgeError::Invalid(format!(
                "{name} is ambiguous; name it by key"
            ))),
        }
    }

    fn forget_session(&self, session: &str, _now: u64) -> Result<Forgotten> {
        Ok(self.lock().forget_session(session, true))
    }

    fn drop_session(&self, session: &str, _now: u64) -> Result<Forgotten> {
        Ok(self.lock().forget_session(session, false))
    }

    fn drop_turns(&self, session: &str, turns: &[u32], from_message: u32) -> Result<u64> {
        Ok(self.lock().drop_turns(&Dropped {
            session,
            turns: turns.iter().copied().collect(),
            from_message,
        }))
    }

    fn forgotten(&self, session: &str) -> Result<bool> {
        Ok(self.lock().forgotten.contains(&forgotten_sha(session)))
    }

    fn session_form(&self, session: &str) -> Result<Option<i8>> {
        let s = self.lock();
        Ok(s.sessions.contains_key(session).then(|| {
            s.forms
                .get(session)
                .copied()
                .unwrap_or(crate::types::form::UNREAD)
        }))
    }

    fn mark_session_form(&self, session: &str, form: i8) -> Result<()> {
        let mut s = self.lock();
        if s.sessions.contains_key(session) {
            s.forms.insert(session.to_owned(), form);
        }
        Ok(())
    }
}

/// Keys of every node (live or not) whose evidence is `path`: the sources of that file's refs.
fn src_keys_of(s: &Inner, path: &str) -> HashSet<String> {
    (s.nodes.values())
        .filter(|n| n.evidence.path.as_deref() == Some(path))
        .map(|n| n.key.clone())
        .collect()
}
