//! The §5.3 ranking over the SQLite store: FTS5 BM25 candidates, personalised PageRank over their
//! 2-hop neighbourhood (petgraph, in memory), name resolution, `open`, `path`, `recent`.

use super::{Sql, degree, edges_of, live_node, node_by_id, nodes_where};
use crate::query::{
    AMBIGUOUS_MAX, Answer, DEFAULT_LIMIT, Found, GROUP_LIMIT, Group, MAX_LIMIT, NodeRef, Opened,
    PATH_DEPTH, PathAnswer, Query, Recent, Seeds, commit_key, disambiguate, group_of, hidden,
    more_of, path_keys, sort_groups, terms, why_of,
};
use crate::types::{Evidence, Node, NodeKind, Origin, Relation};
use petgraph::graphmap::UnGraphMap;
use rusqlite::{Connection, params_from_iter};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

/// FTS5 candidates per query (§5.3).
pub(crate) const FTS_CANDIDATES: usize = 50;
/// The neighbourhood loaded for PageRank, in nodes.
pub(crate) const NEIGHBOURHOOD_CAP: usize = 5_000;
const DAMPING: f64 = 0.85;
const ITERATIONS: usize = 25;

/// Each term as an FTS5 string (`"term"`, inner `"` doubled), joined by `op` (`" "`: implicit
/// AND): no user text is ever FTS5 syntax (F11). With `prefix`, each term of three or more
/// characters matches as a word prefix (`"pars"*`).
fn joined(terms: &[String], op: &str, prefix: bool) -> String {
    (terms.iter())
        .map(|t| {
            let q = format!("\"{}\"", t.replace('"', "\"\""));
            if prefix && t.chars().count() >= 3 {
                q + "*"
            } else {
                q
            }
        })
        .collect::<Vec<_>>()
        .join(op)
}

/// `find`'s passes, best first (FIND.md): 0 every term a whole word of the label or text (the
/// only pass before 0.3.1, and the only one a name resolves on); 1 also a part of the label's
/// names (`host` → `HostService`); 2 also a word prefix (`pars` → `parser`). A hit ranks in the
/// first pass that finds it.
pub(crate) fn passes(terms: &[String], op: &str) -> Vec<String> {
    let exact = joined(terms, op, false);
    let mut out = vec![format!("{{label text}} : ({exact})"), exact];
    if terms.iter().any(|t| t.chars().count() >= 3) {
        out.push(joined(terms, op, true));
    }
    out
}

fn limit(limit: Option<u32>, default: u32) -> usize {
    limit.unwrap_or(default).clamp(1, MAX_LIMIT) as usize
}

pub(crate) fn answer(c: &Connection, q: &Query, seeds: &Seeds) -> Sql<Answer> {
    let mut a = answer_raw(c, q, seeds)?;
    disambiguate(&mut a);
    Ok(a)
}

fn answer_raw(c: &Connection, q: &Query, seeds: &Seeds) -> Sql<Answer> {
    Ok(match q {
        Query::More {
            name,
            relation,
            outgoing,
            kind,
            offset,
            limit,
        } => match resolve(c, name, seeds)? {
            Ok(node) => Answer::More(more_of(
                open(c, &node, usize::MAX)?,
                *relation,
                *outgoing,
                *kind,
                *offset,
                *limit,
            )),
            Err(found) => not_resolved(name, found),
        },
        Query::Open { name, limit: l } => match resolve(c, name, seeds)? {
            Ok(node) => Answer::Opened(open(c, &node, limit(*l, GROUP_LIMIT))?),
            Err(found) => not_resolved(name, found),
        },
        Query::Find {
            text,
            kinds,
            limit: l,
            ..
        } => {
            let hits = find(c, text, kinds, seeds, true)?;
            let mut found = Found {
                text: text.clone(),
                hits: (hits.iter())
                    .take(limit(*l, DEFAULT_LIMIT))
                    .map(|(n, s)| NodeRef::of(n, *s))
                    .collect(),
                searched: super::count(c, "SELECT count(*) FROM nodes WHERE valid_to IS NULL")?,
                chats: Vec::new(),
            };
            found.chats = super::chat::hits(c, &found)?;
            Answer::Found(found)
        }
        Query::Path { from, to } => match (resolve(c, from, seeds)?, resolve(c, to, seeds)?) {
            (Err(found), _) => not_resolved(from, found),
            (_, Err(found)) => not_resolved(to, found),
            (Ok(a), Ok(b)) => match path(c, a.id, b.id)? {
                Some(hops) => {
                    let mut out = Vec::new();
                    for (id, relation, forward) in hops {
                        if let Some(n) = node_by_id(c, id)? {
                            out.push((NodeRef::of(&n, 0.0), relation, forward));
                        }
                    }
                    Answer::Path(PathAnswer {
                        from: NodeRef::of(&a, 0.0),
                        to: NodeRef::of(&b, 0.0),
                        hops: out,
                    })
                }
                None => Answer::NotFound {
                    name: format!("{from} -> {to}"),
                },
            },
        },
        Query::Recent { name, limit: l } => match resolve(c, name, seeds)? {
            Ok(node) => {
                let (chats, chats_more) = super::chat::recent_chats(c, &node)?;
                Answer::Recent(Recent {
                    name: name.clone(),
                    items: recent(c, node.id, limit(*l, DEFAULT_LIMIT))?,
                    chats,
                    chats_more,
                })
            }
            Err(found) => not_resolved(name, found),
        },
        Query::Made { name, limit: l } => match resolve(c, name, seeds)? {
            Ok(node) => Answer::Made(super::chat::made(
                c,
                &node,
                l.unwrap_or(crate::query::MADE_LIMIT),
            )?),
            Err(found) => not_resolved(name, found),
        },
    })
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

/// §5.3 name resolution: a live key; else the live nodes labelled exactly `name` (one → it,
/// several → ambiguous by level then key); else the ranked candidates: the top one when alone or
/// at least twice the second's score, else ambiguous; none → `Err(empty)`. A commit's id, whole
/// or its start, comes before the ranked candidates.
fn resolve(c: &Connection, name: &str, seeds: &Seeds) -> Sql<Result<Node, Vec<NodeRef>>> {
    if let Some(n) = live_node(c, name)? {
        return Ok(Ok(n));
    }
    for key in path_keys(name) {
        if let Some(n) = live_node(c, &key)? {
            return Ok(Ok(n));
        }
    }
    let mut exact = nodes_where(c, "label = ?1 AND valid_to IS NULL", [name])?;
    if exact.len() == 1 {
        return Ok(Ok(exact.remove(0)));
    }
    if !exact.is_empty() {
        exact.sort_by(|a, b| a.level.cmp(&b.level).then(a.key.cmp(&b.key)));
        // One node at the lowest level is the concept the label names (KC6: a package, its root
        // module and the dependency on it share the label the map shows).
        if exact[1].level > exact[0].level {
            return Ok(Ok(exact.remove(0)));
        }
        return Ok(Err(exact
            .iter()
            .take(AMBIGUOUS_MAX)
            .map(|n| NodeRef::of(n, 0.0))
            .collect()));
    }
    if name.contains("::") {
        // T100-008: `StockStore::add_product`, as a key and a work record write it. `#` ends a
        // key's name, before the number that tells two of one name apart.
        if let Some(n) = live_node(c, &format!("sym:{name}"))? {
            return Ok(Ok(n));
        }
        let mut found = nodes_where(
            c,
            "kind = 'symbol' AND instr(key || '#', '::' || ?1 || '#') > 0 AND valid_to IS NULL \
             ORDER BY key",
            [name],
        )?;
        if found.len() == 1 {
            return Ok(Ok(found.remove(0)));
        }
        if !found.is_empty() {
            return Ok(Err(found
                .iter()
                .take(AMBIGUOUS_MAX)
                .map(|n| NodeRef::of(n, 0.0))
                .collect()));
        }
    }
    if let Some(key) = commit_key(name) {
        // Every key that starts with it: `g` comes after the last hex digit.
        let mut commits = nodes_where(
            c,
            "key >= ?1 AND key < ?1 || 'g' AND valid_to IS NULL ORDER BY key",
            [key],
        )?;
        if commits.len() == 1 {
            return Ok(Ok(commits.remove(0)));
        }
        if !commits.is_empty() {
            return Ok(Err(commits
                .iter()
                .take(AMBIGUOUS_MAX)
                .map(|n| NodeRef::of(n, 0.0))
                .collect()));
        }
    }
    // A name resolves only on every term: no any-term fallback.
    let mut hits = find(c, name, &[], seeds, false)?;
    Ok(match hits.as_slice() {
        [] => Err(Vec::new()),
        [_] => Ok(hits.remove(0).0),
        [(_, s1), (_, s2), ..] if *s1 >= 2.0 * *s2 => Ok(hits.remove(0).0),
        _ => Err(hits
            .iter()
            .take(AMBIGUOUS_MAX)
            .map(|(n, s)| NodeRef::of(n, *s))
            .collect()),
    })
}

/// Find: the top FTS5 hits (`bm25(nodes_fts, 3.0, 1.0, 0.0, 2.0)`: label, text, key, parts;
/// live, `kinds`) of each of [`passes`] in turn, re-scored `0.6 × bm25_norm + 0.4 × ppr_norm`
/// and ranked by pass first (with one pass found, the score is exactly that); ties by level,
/// newest `observed_at`, key. `any`: every pass, and any term when no node holds them all; a
/// name (`!any`) resolves on the first pass only.
pub(crate) fn find(
    c: &Connection,
    text: &str,
    kinds: &[NodeKind],
    seeds: &Seeds,
    any: bool,
) -> Sql<Vec<(Node, f32)>> {
    let terms = terms(text);
    if terms.is_empty() {
        return Ok(Vec::new());
    }
    // Binary and generated files only when files are asked for (A-K5). `IS 1`, not `= 1`: an
    // ordinary file has neither key, and `NULL = 1` made the whole test NULL, so no ordinary
    // file was ever found (FIND.md; `MemStore::hidden_file` was right).
    let hidden = if kinds.contains(&NodeKind::File) {
        ""
    } else {
        " AND NOT (n.kind = 'file' AND (json_extract(n.extra, '$.binary') IS 1 \
         OR json_extract(n.extra, '$.generated') IS 1))"
    };
    let kind_filter = if kinds.is_empty() {
        hidden.to_owned()
    } else {
        // The kind names are this crate's constants, never user text.
        let names: Vec<String> = kinds.iter().map(|k| format!("'{}'", k.as_str())).collect();
        format!(" AND n.kind IN ({}){hidden}", names.join(", "))
    };
    let mut st = c.prepare(&format!(
        "SELECT n.id, -bm25(nodes_fts, 3.0, 1.0, 0.0, 2.0) AS score FROM nodes_fts \
         JOIN nodes n ON n.id = nodes_fts.rowid \
         WHERE nodes_fts MATCH ?1 AND n.valid_to IS NULL{kind_filter} \
         ORDER BY score DESC, n.id LIMIT ?2"
    ))?;
    // (id, bm25, pass): each pass adds what the earlier ones did not find, up to the cap.
    let mut raw: Vec<(i64, f64, usize)> = Vec::new();
    let mut run = |op: &str, raw: &mut Vec<(i64, f64, usize)>| -> Sql<()> {
        let mut seen: HashSet<i64> = HashSet::new();
        let all = passes(&terms, op);
        // A name resolves on whole words only, as before 0.3.1.
        let used = if any { all.len() } else { 1 };
        for (pass, q) in all.iter().take(used).enumerate() {
            if raw.len() >= FTS_CANDIDATES {
                break;
            }
            let cap = (FTS_CANDIDATES + raw.len()) as i64;
            let rows: Vec<(i64, f64)> = st
                .query_map(rusqlite::params![q, cap], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Sql<_>>()?;
            for (id, bm) in rows {
                if raw.len() < FTS_CANDIDATES && seen.insert(id) {
                    raw.push((id, bm, pass));
                }
            }
        }
        Ok(())
    };
    run(" ", &mut raw)?;
    // Every term first; when no node holds them all, any term (a question's words, KC6).
    if any && raw.is_empty() && terms.len() > 1 {
        run(" OR ", &mut raw)?;
    }
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    let hit_ids: Vec<i64> = raw.iter().map(|(id, _, _)| *id).collect();
    let ppr = pagerank(c, &hit_ids, &seed_ids(c, seeds)?)?;
    // BM25 is normalised within its pass (each pass is its own query); the passes found are
    // bands of the score, best on top, so the score falls as the list goes down.
    let mut found: Vec<usize> = raw.iter().map(|(_, _, p)| *p).collect();
    found.sort_unstable();
    found.dedup();
    let max_bm = |pass: usize| {
        (raw.iter())
            .filter(|(_, _, p)| *p == pass)
            .map(|(_, s, _)| *s)
            .fold(0.0, f64::max)
    };
    let max_pr = hit_ids
        .iter()
        .map(|id| ppr.get(id).copied().unwrap_or(0.0))
        .fold(0.0, f64::max);
    let norm = |v: f64, max: f64| if max > 0.0 { v / max } else { 0.0 };
    let bands = found.len() as f64;
    let mut out = Vec::new();
    for &(id, bm, pass) in &raw {
        let Some(node) = node_by_id(c, id)? else {
            continue;
        };
        let pr = ppr.get(&id).copied().unwrap_or(0.0);
        let score = 0.6 * norm(bm, max_bm(pass)) + 0.4 * norm(pr, max_pr);
        let band = found.iter().position(|p| *p == pass).unwrap_or(0) as f64;
        out.push((node, pass, ((score + bands - 1.0 - band) / bands) as f32));
    }
    out.sort_by(|(a, pa, sa), (b, pb, sb)| {
        pa.cmp(pb)
            .then(sb.total_cmp(sa))
            .then(a.level.cmp(&b.level))
            .then(b.observed_at.cmp(&a.observed_at))
            .then(a.key.cmp(&b.key))
    });
    Ok(out.into_iter().map(|(n, _, s)| (n, s)).collect())
}

/// The live nodes the seeds name: `file:<path>` for each path, every live `Symbol` labelled
/// each name. The session itself is not a seed (§6).
fn seed_ids(c: &Connection, seeds: &Seeds) -> Sql<Vec<i64>> {
    let mut ids = Vec::new();
    for p in &seeds.paths {
        ids.extend(live_node(c, &format!("file:{p}"))?.map(|n| n.id));
    }
    if !seeds.names.is_empty() {
        let marks = vec!["?"; seeds.names.len()].join(", ");
        let mut st = c.prepare(&format!(
            "SELECT id FROM nodes INDEXED BY nodes_label \
             WHERE kind = 'symbol' AND valid_to IS NULL AND label IN ({marks})"
        ))?;
        let named: Vec<i64> = st
            .query_map(params_from_iter(&seeds.names), |r| r.get(0))?
            .collect::<Sql<_>>()?;
        ids.extend(named);
    }
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}

/// Personalised PageRank over the 2-hop neighbourhood of `hits` and `seeds` (at most
/// [`NEIGHBOURHOOD_CAP`] nodes, undirected), the teleport vector split evenly over both.
fn pagerank(c: &Connection, hits: &[i64], seeds: &[i64]) -> Sql<HashMap<i64, f64>> {
    let mut graph: UnGraphMap<i64, ()> = UnGraphMap::new();
    let mut anchors: Vec<i64> = hits.iter().chain(seeds).copied().collect();
    anchors.sort_unstable();
    anchors.dedup();
    let mut seen: HashSet<i64> = anchors.iter().copied().collect();
    for id in &anchors {
        graph.add_node(*id);
    }
    let mut pairs: Vec<(i64, i64)> = Vec::new();
    let mut frontier = anchors.clone();
    let mut st = c.prepare_cached(
        "SELECT src, dst FROM edges WHERE valid_to IS NULL AND src = ?1 \
         UNION ALL SELECT src, dst FROM edges WHERE valid_to IS NULL AND dst = ?1",
    )?;
    'hops: for _ in 0..2 {
        let mut next = Vec::new();
        for at in frontier {
            let edges: Vec<(i64, i64)> = st
                .query_map([at], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Sql<_>>()?;
            for (s, d) in edges {
                let other = if s == at { d } else { s };
                if !seen.contains(&other) {
                    if seen.len() >= NEIGHBOURHOOD_CAP {
                        break 'hops;
                    }
                    seen.insert(other);
                    graph.add_node(other);
                    next.push(other);
                }
                pairs.push((s, d));
            }
        }
        frontier = next;
    }
    for (s, d) in pairs {
        if s != d && graph.contains_node(s) && graph.contains_node(d) {
            graph.add_edge(s, d, ());
        }
    }
    let teleport = 1.0 / anchors.len() as f64;
    let p = |id: i64| {
        if anchors.binary_search(&id).is_ok() {
            teleport
        } else {
            0.0
        }
    };
    let mut rank: HashMap<i64, f64> = graph.nodes().map(|n| (n, p(n))).collect();
    for _ in 0..ITERATIONS {
        let mut next: HashMap<i64, f64> =
            graph.nodes().map(|n| (n, (1.0 - DAMPING) * p(n))).collect();
        let mut dangling = 0.0;
        for n in graph.nodes() {
            let degree = graph.neighbors(n).count();
            if degree == 0 {
                dangling += rank[&n];
                continue;
            }
            let share = DAMPING * rank[&n] / degree as f64;
            for m in graph.neighbors(n) {
                *next.get_mut(&m).expect("graph node") += share;
            }
        }
        for a in &anchors {
            *next.get_mut(a).expect("anchor") += DAMPING * dangling * teleport;
        }
        rank = next;
    }
    Ok(rank)
}

/// Open: parents (sources of live `contains` into the node), groups by `(relation, outgoing)`
/// (`contains` out, `contains` in, then `total` descending, relation, outgoing first; nodes by
/// degree then key, at most `limit`), evidence (the node's then its group nodes', with a path,
/// distinct, at most 5), notes (`model` nodes reached by `supports`/`groups`).
fn open(c: &Connection, node: &Node, limit: usize) -> Sql<Opened> {
    let mut groups: BTreeMap<(Relation, bool, Option<NodeKind>), Vec<i64>> = BTreeMap::new();
    let mut notes: Vec<NodeRef> = Vec::new();
    let mut nodes: HashMap<i64, Node> = HashMap::new();
    let mut whys: HashMap<(Relation, bool, i64), String> = HashMap::new();
    for e in edges_of(c, node.id)? {
        if hidden(&e, Some(&node.key)) {
            continue;
        }
        let outgoing = e.src == node.id;
        let other = if outgoing { e.dst } else { e.src };
        if !nodes.contains_key(&other)
            && let Some(n) = node_by_id(c, other)?.filter(Node::live)
        {
            nodes.insert(other, n);
        }
        let Some(other) = nodes.get(&other) else {
            continue;
        };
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
    let parents: Vec<NodeRef> = (groups.get(&(Relation::Contains, false, None)).into_iter())
        .flatten()
        .filter_map(|id| nodes.get(id))
        .map(|n| NodeRef::of(n, 0.0))
        .collect();
    let mut out: Vec<Group> = Vec::new();
    for ((relation, outgoing, kind), mut ids) in groups {
        ids.sort_unstable();
        ids.dedup();
        let mut members: Vec<(usize, &Node)> = Vec::new();
        for id in &ids {
            if let Some(n) = nodes.get(id) {
                members.push((degree(c, *id)?, n));
            }
        }
        members.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.key.cmp(&b.1.key)));
        out.push(Group {
            relation,
            outgoing,
            kind,
            total: members.len() as u32,
            nodes: (members.into_iter())
                .take(limit)
                .map(|(d, n)| NodeRef {
                    why: whys.remove(&(relation, outgoing, n.id)),
                    ..NodeRef::of(n, d as f32)
                })
                .collect(),
        });
    }
    // CH3: what came out of a chat (§4.3), beside its own edges.
    let (mut commits, mut changed) = (Vec::new(), Vec::new());
    if node.kind == NodeKind::Session {
        let (more, made, lines) = super::chat::groups(c, node, limit)?;
        out.extend(more);
        commits = made;
        changed = lines;
    }
    sort_groups(node.kind, &mut out);
    let mut evidence: Vec<Evidence> = Vec::new();
    let candidates = std::iter::once(&node.evidence)
        .chain(out.iter().flat_map(|g| g.nodes.iter().map(|n| &n.evidence)));
    for ev in candidates {
        if ev.path.is_some() && !evidence.contains(ev) && evidence.len() < 5 {
            evidence.push(ev.clone());
        }
    }
    Ok(Opened {
        node: node.clone(),
        parents,
        groups: out,
        evidence,
        notes,
        commits,
        changed,
        team: Default::default(),
        records: Vec::new(),
    })
}

/// Undirected BFS over live edges, neighbours in edge-id order, depth ≤ [`PATH_DEPTH`]; the hops
/// exclude the start.
fn path(c: &Connection, from: i64, to: i64) -> Sql<Option<Vec<(i64, Relation, bool)>>> {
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
        for e in edges_of(c, at)?.into_iter().filter(|e| !hidden(e, None)) {
            let (next, forward) = if e.src == at {
                (e.dst, true)
            } else {
                (e.src, false)
            };
            if depth.contains_key(&next) || !node_by_id(c, next)?.is_some_and(|n| n.live()) {
                continue;
            }
            depth.insert(next, depth[&at] + 1);
            prev.insert(next, (at, e.relation, forward));
            queue.push_back(next);
        }
    }
    if !depth.contains_key(&to) {
        return Ok(None);
    }
    let mut hops = Vec::new();
    let mut at = to;
    while at != from {
        let (before, relation, forward) = prev[&at];
        hops.push((at, relation, forward));
        at = before;
    }
    hops.reverse();
    Ok(Some(hops))
}

/// `Turn`, `Call`, `Verdict`, `Decision`, `Problem` nodes within 2 undirected hops, newest
/// `valid_from` first, then key.
fn recent(c: &Connection, start: i64, limit: usize) -> Sql<Vec<NodeRef>> {
    let mut seen: HashSet<i64> = HashSet::from([start]);
    let mut frontier = vec![start];
    for _ in 0..2 {
        let mut next = Vec::new();
        for at in frontier {
            for e in edges_of(c, at)?.into_iter().filter(|e| !hidden(e, None)) {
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
    let mut items: Vec<Node> = Vec::new();
    for id in seen.into_iter().filter(|id| *id != start) {
        if let Some(n) = node_by_id(c, id)?.filter(|n| kinds.contains(&n.kind)) {
            items.push(n);
        }
    }
    items.sort_by(|a, b| b.valid_from.cmp(&a.valid_from).then(a.key.cmp(&b.key)));
    Ok(items
        .iter()
        .take(limit)
        .map(|n| NodeRef::of(n, 0.0))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fts_terms_are_quoted_strings() {
        assert_eq!(
            joined(&terms("Store::open(x) -y"), " ", false),
            "\"store\" \"open\" \"x\" \"y\""
        );
        assert_eq!(joined(&["a\"b".into()], " ", false), "\"a\"\"b\"");
    }

    #[test]
    fn passes_go_from_whole_words_to_parts_to_prefixes() {
        let t = |s: &str| terms(s);
        assert_eq!(
            passes(&t("pars ab"), " "),
            [
                "{label text} : (\"pars\" \"ab\")",
                "\"pars\" \"ab\"",
                "\"pars\"* \"ab\""
            ]
        );
        // No term long enough for a prefix: no third pass.
        assert_eq!(passes(&t("ab"), " OR ").len(), 2);
        assert_eq!(passes(&t("a b"), " OR ")[1], "\"a\" OR \"b\"");
    }
}
