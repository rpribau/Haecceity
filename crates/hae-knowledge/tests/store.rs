//! KC1: `SqliteStore` follows the `Store` contract exactly as `MemStore` (the reference): every
//! scenario of `tests/mem_store.rs` runs against both stores and their states are compared node by
//! node and edge by edge; then what only the SQLite store has (§4, §10 row Store): files and
//! modes, the format check, `quick_check`, two connections, the FTS triggers.

use hae_knowledge::*;
use serde_json::json;
use std::path::Path;
use tempfile::TempDir;

fn node(key: &str, kind: NodeKind, label: &str, path: Option<&str>) -> NewNode {
    NewNode {
        key: key.into(),
        kind,
        label: label.into(),
        text: String::new(),
        origin: Origin::Det,
        source: "walk".into(),
        confidence: 1.0,
        evidence: Evidence {
            path: path.map(Into::into),
            ..Evidence::default()
        },
        valid_from: 1,
        extra: json!({}),
        trust: Trust::Structural,
        author: None,
        packet: None,
    }
}

fn edge(src: &str, relation: Relation, dst: &str, path: Option<&str>) -> NewEdge {
    NewEdge {
        src_key: src.into(),
        dst_key: dst.into(),
        relation,
        origin: Origin::Det,
        source: "walk".into(),
        confidence: 1.0,
        evidence: Evidence {
            path: path.map(Into::into),
            ..Evidence::default()
        },
        valid_from: 1,
        trust: Trust::Structural,
        author: None,
        packet: None,
        extra: serde_json::json!({}),
    }
}

fn seen(path: &str, sha: &str) -> FileSeen {
    FileSeen {
        path: path.into(),
        sha256: sha.into(),
        bytes: 1,
        mtime: 1,
        language: Some("rust".into()),
    }
}

fn reference(key: &str, name: &str, start: u32) -> UnresolvedRef {
    UnresolvedRef {
        src_key: key.into(),
        name: name.into(),
        relation: Relation::Calls,
        start,
        end: start,
    }
}

/// The `mem_store.rs` project: package `core`, module `src`, `src/a.rs` (`run`, `helper`),
/// `src/b.rs` (`main`).
fn project() -> Batch {
    let mut b = Batch {
        nodes: vec![
            node("pkg:.", NodeKind::Package, "core", None),
            node("mod:src", NodeKind::Module, "src", None),
            node("file:src/a.rs", NodeKind::File, "a.rs", Some("src/a.rs")),
            node("file:src/b.rs", NodeKind::File, "b.rs", Some("src/b.rs")),
            node(
                "sym:src/a.rs::run",
                NodeKind::Symbol,
                "run",
                Some("src/a.rs"),
            ),
            node(
                "sym:src/a.rs::helper",
                NodeKind::Symbol,
                "helper",
                Some("src/a.rs"),
            ),
            node(
                "sym:src/b.rs::main",
                NodeKind::Symbol,
                "main",
                Some("src/b.rs"),
            ),
        ],
        edges: vec![
            edge("pkg:.", Relation::Contains, "mod:src", None),
            edge("mod:src", Relation::Contains, "file:src/a.rs", None),
            edge("mod:src", Relation::Contains, "file:src/b.rs", None),
            edge(
                "file:src/a.rs",
                Relation::Defines,
                "sym:src/a.rs::run",
                Some("src/a.rs"),
            ),
            edge(
                "file:src/a.rs",
                Relation::Defines,
                "sym:src/a.rs::helper",
                Some("src/a.rs"),
            ),
            edge(
                "file:src/b.rs",
                Relation::Defines,
                "sym:src/b.rs::main",
                Some("src/b.rs"),
            ),
        ],
        refs: vec![
            reference("sym:src/b.rs::main", "run", 2),
            reference("sym:src/a.rs::run", "helper", 5),
        ],
        replaces_files: vec![seen("src/a.rs", "h1"), seen("src/b.rs", "h2")],
        ..Batch::default()
    };
    b.sort();
    b
}

/// Both stores: the reference and a fresh SQLite store in its own temp dir.
struct Pair {
    mem: MemStore,
    sql: SqliteStore,
    _dir: TempDir,
}

impl Pair {
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        let sql = SqliteStore::open(&dir.path().join("store"), Path::new("/proj"), 1).unwrap();
        Pair {
            mem: MemStore::new(),
            sql,
            _dir: dir,
        }
    }

    fn both(&self) -> [&dyn Store; 2] {
        [&self.mem, &self.sql]
    }

    /// Apply to both; the `Applied` counts must agree.
    fn apply(&self, batch: Batch, now: u64) -> Applied {
        let a = self.mem.apply(batch.clone(), now).unwrap();
        let b = self.sql.apply(batch, now).unwrap();
        assert_eq!(a, b, "Applied differs (mem, sqlite)");
        a
    }

    /// Both stores hold the same rows for `keys`: every node's fields and every live edge.
    fn same(&self, keys: &[&str]) {
        assert_eq!(dump(&self.mem, keys), dump(&self.sql, keys));
        assert_eq!(
            self.mem.stats().unwrap().nodes,
            self.sql.stats().unwrap().nodes
        );
        assert_eq!(
            self.mem.stats().unwrap().edges,
            self.sql.stats().unwrap().edges
        );
        assert_eq!(self.mem.files().unwrap(), self.sql.files().unwrap());
        assert_eq!(self.mem.map_facts().unwrap(), self.sql.map_facts().unwrap());
    }
}

/// What a store says about `keys`: the node (without its id) and its live edges by key.
fn dump(store: &dyn Store, keys: &[&str]) -> Vec<serde_json::Value> {
    keys.iter()
        .map(|key| {
            let Some(n) = store.node(key).unwrap() else {
                return json!({ "key": key, "absent": true });
            };
            let mut edges: Vec<serde_json::Value> = store
                .edges_of(n.id)
                .unwrap()
                .into_iter()
                .map(|e| {
                    let end = |id| store.node_by_id(id).unwrap().unwrap().key;
                    json!([
                        end(e.src),
                        e.relation,
                        end(e.dst),
                        e.confidence,
                        e.origin,
                        e.evidence,
                        e.valid_from
                    ])
                })
                .collect();
            edges.sort_by_key(|e| e.to_string());
            json!({
                "key": n.key, "kind": n.kind, "label": n.label, "text": n.text, "origin": n.origin,
                "evidence": n.evidence, "valid_from": n.valid_from, "valid_to": n.valid_to,
                "observed_at": n.observed_at, "expired_at": n.expired_at, "extra": n.extra,
                "confidence": n.confidence, "edges": edges,
            })
        })
        .collect()
}

const KEYS: &[&str] = &[
    "pkg:.",
    "mod:src",
    "file:src/a.rs",
    "file:src/b.rs",
    "file:src/c.rs",
    "sym:src/a.rs::run",
    "sym:src/a.rs::helper",
    "sym:src/b.rs::main",
    "sym:src/c.rs::later",
    "conv:.",
    "ses:s1",
    "turn:s1/1",
    "fact:f",
    "topic:t",
];

fn calls(store: &dyn Store, key: &str) -> Vec<(String, f32)> {
    let n = store.node(key).unwrap().unwrap();
    let mut out: Vec<(String, f32)> = store
        .edges_of(n.id)
        .unwrap()
        .into_iter()
        .filter(|e| e.relation == Relation::Calls && e.src == n.id)
        .map(|e| (store.node_by_id(e.dst).unwrap().unwrap().key, e.confidence))
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

#[test]
fn apply_is_idempotent_also_for_edges_without_evidence() {
    let p = Pair::new();
    let first = p.apply(project(), 10);
    assert_eq!((first.inserted, first.resolved_refs), (13, 2), "{first:?}");
    let again = p.apply(project(), 11);
    assert_eq!(again.inserted, 0, "{again:?}");
    for store in p.both() {
        assert_eq!(store.stats().unwrap().nodes, 7);
        let pkg = store.node("pkg:.").unwrap().unwrap();
        assert_eq!(
            store.edges_of(pkg.id).unwrap().len(),
            1,
            "one contains edge"
        );
    }
    p.same(KEYS);
}

#[test]
fn names_resolve_same_file_then_package() {
    let p = Pair::new();
    p.apply(project(), 10);
    for store in p.both() {
        assert_eq!(
            calls(store, "sym:src/a.rs::run"),
            [("sym:src/a.rs::helper".to_owned(), 1.0)]
        );
        assert_eq!(
            calls(store, "sym:src/b.rs::main"),
            [("sym:src/a.rs::run".to_owned(), 0.7)]
        );
    }
    p.same(KEYS);
}

#[test]
fn a_later_batch_claims_an_unresolved_name() {
    let p = Pair::new();
    let mut b = project();
    b.refs.push(reference("sym:src/b.rs::main", "later", 3));
    p.apply(b, 10);
    let mut c = Batch {
        nodes: vec![
            node("file:src/c.rs", NodeKind::File, "c.rs", Some("src/c.rs")),
            node(
                "sym:src/c.rs::later",
                NodeKind::Symbol,
                "later",
                Some("src/c.rs"),
            ),
        ],
        edges: vec![edge(
            "file:src/c.rs",
            Relation::Defines,
            "sym:src/c.rs::later",
            Some("src/c.rs"),
        )],
        replaces_files: vec![seen("src/c.rs", "h3")],
        ..Batch::default()
    };
    c.sort();
    p.apply(c, 11);
    for store in p.both() {
        let got = calls(store, "sym:src/b.rs::main");
        assert!(
            got.contains(&("sym:src/c.rs::later".to_owned(), 0.7)),
            "{got:?}"
        );
        assert_eq!(got.len(), 2);
    }
    p.same(KEYS);
}

#[test]
fn more_than_five_candidates_resolve_nowhere() {
    let p = Pair::new();
    let mut b = project();
    for i in 0..6 {
        let path = format!("src/n{i}.rs");
        b.nodes.push(node(
            &format!("sym:{path}::new"),
            NodeKind::Symbol,
            "new",
            Some(&path),
        ));
    }
    b.refs.push(reference("sym:src/b.rs::main", "new", 4));
    p.apply(b, 10);
    for store in p.both() {
        assert_eq!(
            calls(store, "sym:src/b.rs::main"),
            [("sym:src/a.rs::run".to_owned(), 0.7)]
        );
    }
    p.same(KEYS);
}

#[test]
fn two_to_five_candidates_share_the_confidence_and_expire_when_claimed_locally() {
    let p = Pair::new();
    let mut b = project();
    for i in 0..2 {
        let path = format!("src/n{i}.rs");
        b.nodes.push(node(
            &format!("sym:{path}::go"),
            NodeKind::Symbol,
            "go",
            Some(&path),
        ));
    }
    b.refs.push(reference("sym:src/b.rs::main", "go", 6));
    p.apply(b, 10);
    for store in p.both() {
        let got = calls(store, "sym:src/b.rs::main");
        assert!(
            got.contains(&("sym:src/n0.rs::go".to_owned(), 0.35)),
            "{got:?}"
        );
    }
    // A `go` appears in the caller's own file: the package-wide resolutions expire.
    let mut c = project();
    c.nodes.push(node(
        "sym:src/b.rs::go",
        NodeKind::Symbol,
        "go",
        Some("src/b.rs"),
    ));
    c.refs.push(reference("sym:src/b.rs::main", "go", 6));
    c.sort();
    p.apply(c, 11);
    for store in p.both() {
        let got = calls(store, "sym:src/b.rs::main");
        assert!(
            got.contains(&("sym:src/b.rs::go".to_owned(), 1.0)),
            "{got:?}"
        );
        assert!(
            !got.iter().any(|(k, _)| k == "sym:src/n0.rs::go"),
            "{got:?}"
        );
    }
    p.same(
        &[
            KEYS,
            &["sym:src/b.rs::go", "sym:src/n0.rs::go", "sym:src/n1.rs::go"],
        ]
        .concat(),
    );
}

/// KC1 amendment (found by KC2): two refs from one symbol on one line (`run(helper())`) each keep
/// their edge; the stale rule only expires earlier targets of the same name.
#[test]
fn two_refs_on_one_line_both_stay_live() {
    let p = Pair::new();
    let mut b = project();
    b.refs.push(reference("sym:src/b.rs::main", "helper", 2));
    b.sort();
    p.apply(b.clone(), 10);
    let both = [
        ("sym:src/a.rs::helper".to_owned(), 0.7),
        ("sym:src/a.rs::run".to_owned(), 0.7),
    ];
    for store in p.both() {
        assert_eq!(calls(store, "sym:src/b.rs::main"), both);
    }
    // Re-resolving (the same batch again, or a later batch naming one of them) keeps both.
    p.apply(b, 11);
    // A second `run` in the package: the `run` ref is re-resolved, the `helper` edge stays.
    let c = Batch {
        nodes: vec![node(
            "sym:src/c.rs::run",
            NodeKind::Symbol,
            "run",
            Some("src/c.rs"),
        )],
        ..Batch::default()
    };
    p.apply(c, 12);
    for store in p.both() {
        let got = calls(store, "sym:src/b.rs::main");
        assert!(
            got.contains(&("sym:src/a.rs::helper".to_owned(), 0.7)),
            "{got:?}"
        );
        assert!(
            got.contains(&("sym:src/a.rs::run".to_owned(), 0.35)),
            "{got:?}"
        );
        assert!(
            got.contains(&("sym:src/c.rs::run".to_owned(), 0.35)),
            "{got:?}"
        );
    }
    p.same(&[KEYS, &["sym:src/c.rs::run"]].concat());
}

#[test]
fn replace_expires_what_the_file_no_longer_says() {
    let p = Pair::new();
    p.apply(project(), 10);
    let mut again = Batch {
        nodes: vec![
            node("file:src/a.rs", NodeKind::File, "a.rs", Some("src/a.rs")),
            node(
                "sym:src/a.rs::run",
                NodeKind::Symbol,
                "run",
                Some("src/a.rs"),
            ),
        ],
        edges: vec![edge(
            "file:src/a.rs",
            Relation::Defines,
            "sym:src/a.rs::run",
            Some("src/a.rs"),
        )],
        replaces_files: vec![seen("src/a.rs", "h1b")],
        ..Batch::default()
    };
    again.sort();
    let applied = p.apply(again, 20);
    assert_eq!(applied.expired, 1, "{applied:?}");
    for store in p.both() {
        let helper = store.node("sym:src/a.rs::helper").unwrap().unwrap();
        assert_eq!((helper.valid_to, helper.expired_at), (Some(20), Some(20)));
        assert!(calls(store, "sym:src/a.rs::run").is_empty());
        assert_eq!(store.files().unwrap()[0].sha256, "h1b");
    }
    p.same(KEYS);
    p.apply(project(), 30);
    for store in p.both() {
        assert!(store.node("sym:src/a.rs::helper").unwrap().unwrap().live());
    }
    p.same(KEYS);
}

#[test]
fn gone_files_and_expire_path() {
    let p = Pair::new();
    p.apply(project(), 10);
    p.apply(
        Batch {
            gone_files: vec!["src/b.rs".into()],
            ..Batch::default()
        },
        20,
    );
    for store in p.both() {
        assert!(!store.node("sym:src/b.rs::main").unwrap().unwrap().live());
        assert_eq!(store.files().unwrap().len(), 1);
        assert_eq!(store.expire_path("src/a.rs", 21).unwrap(), 3);
        assert!(store.files().unwrap().is_empty());
    }
    p.same(KEYS);
}

#[test]
fn seen_files_refresh_only_the_cache() {
    let p = Pair::new();
    p.apply(project(), 10);
    let mut moved = seen("src/a.rs", "h1");
    moved.mtime = 99;
    p.apply(
        Batch {
            seen_files: vec![moved.clone()],
            ..Batch::default()
        },
        20,
    );
    for store in p.both() {
        assert!(store.node("sym:src/a.rs::helper").unwrap().unwrap().live());
        assert_eq!(store.files().unwrap()[0], moved);
        assert_eq!(store.stats().unwrap().last_build_at, Some(20));
    }
    p.same(KEYS);
}

#[test]
fn model_items_outside_the_ontology_are_rejected() {
    let p = Pair::new();
    p.apply(project(), 10);
    let mut file = node("file:x", NodeKind::File, "x", None);
    file.origin = Origin::Model;
    let mut fact = node("fact:f", NodeKind::Fact, "f", None);
    fact.origin = Origin::Model;
    let mut bad = edge("fact:f", Relation::Calls, "pkg:.", None);
    bad.origin = Origin::Model;
    let mut good = edge("fact:f", Relation::Supports, "sym:src/a.rs::run", None);
    good.origin = Origin::Model;
    let dangling = edge("fact:f", Relation::Supports, "nope", None);
    let applied = p.apply(
        Batch {
            nodes: vec![file, fact],
            edges: vec![bad, good, dangling],
            ..Batch::default()
        },
        11,
    );
    assert_eq!(applied.rejected_items, 3, "{applied:?}");
    p.same(KEYS);
    for store in p.both() {
        assert_eq!(store.stats().unwrap().model_nodes, 1);
        let id = store.node("fact:f").unwrap().unwrap().id;
        assert!(store.reject(id, 12).unwrap());
        assert!(!store.reject(id, 13).unwrap());
        let rejected = store.node("fact:f").unwrap().unwrap();
        // T49-005: a rejection is marked as one and stays the model's (never `origin = user`).
        assert_eq!(
            (
                rejected.origin,
                rejected.valid_to,
                &rejected.extra["rejected"]
            ),
            (Origin::Model, Some(12), &serde_json::json!(true))
        );
        let pkg = store.node("pkg:.").unwrap().unwrap().id;
        assert!(!store.reject(pkg, 13).unwrap());
    }
    p.same(KEYS);
}

fn conversation() -> Batch {
    let mut turn = node("turn:s1/1", NodeKind::Turn, "prompt 1", None);
    turn.evidence.session = Some("s1".into());
    turn.valid_from = 101;
    let mut ses = node("ses:s1", NodeKind::Session, "fix run", None);
    ses.valid_from = 100;
    Batch {
        nodes: vec![
            node("conv:.", NodeKind::Conversations, "Conversations", None),
            ses,
            turn,
        ],
        edges: vec![
            edge("conv:.", Relation::Contains, "ses:s1", None),
            edge("ses:s1", Relation::Contains, "turn:s1/1", None),
            edge("turn:s1/1", Relation::Touches, "file:src/a.rs", None),
        ],
        derive: vec![Derive::About {
            session: "s1".into(),
            turn: 1,
            paths: vec!["src/a.rs".into(), "nope".into()],
        }],
        ..Batch::default()
    }
}

#[test]
fn about_edges_are_derived_by_the_store() {
    let p = Pair::new();
    p.apply(project(), 10);
    p.apply(conversation(), 100);
    for store in p.both() {
        let turn = store.node("turn:s1/1").unwrap().unwrap();
        let about: Vec<String> = store
            .edges_of(turn.id)
            .unwrap()
            .into_iter()
            .filter(|e| e.relation == Relation::About)
            .map(|e| store.node_by_id(e.dst).unwrap().unwrap().key)
            .collect();
        assert_eq!(about, ["mod:src"]);
        let facts = store.map_facts().unwrap();
        assert_eq!(facts.most_about[0].key, "pkg:.");
        assert_eq!((facts.sessions, facts.last_session_at), (1, Some(100)));
    }
    p.same(KEYS);
}

/// Answers both stores must agree on (every rule but `Find`'s scoring, §5.2).
fn answers(store: &dyn Store) -> Vec<Answer> {
    let seeds = Seeds::default();
    let q = |q: Query| {
        let mut a = store.answer(&q, &seeds).unwrap();
        // Ids are each store's own; the keys are compared.
        strip_ids(&mut a);
        a
    };
    vec![
        q(Query::Open {
            name: "src".into(),
            limit: None,
        }),
        q(Query::Open {
            name: "zzz".into(),
            limit: None,
        }),
        q(Query::Path {
            from: "main".into(),
            to: "helper".into(),
        }),
        q(Query::Path {
            from: "main".into(),
            to: "conv:.".into(),
        }),
        q(Query::Recent {
            name: "a.rs".into(),
            limit: None,
        }),
        q(Query::Open {
            name: "sym:src/a.rs::run".into(),
            limit: Some(1),
        }),
    ]
}

fn strip_ids(a: &mut Answer) {
    let r = |n: &mut NodeRef| n.id = 0;
    match a {
        Answer::Opened(o) => {
            o.node.id = 0;
            o.parents.iter_mut().for_each(r);
            o.groups
                .iter_mut()
                .flat_map(|g| g.nodes.iter_mut())
                .for_each(r);
            o.notes.iter_mut().for_each(r);
        }
        Answer::Found(f) => f.hits.iter_mut().for_each(r),
        Answer::Path(p) => {
            r(&mut p.from);
            r(&mut p.to);
            p.hops.iter_mut().for_each(|(n, _, _)| r(n));
        }
        Answer::Recent(x) => x.items.iter_mut().for_each(r),
        Answer::More(m) => {
            r(&mut m.node);
            m.group.nodes.iter_mut().for_each(r);
        }
        Answer::Ambiguous { candidates, .. } => candidates.iter_mut().for_each(r),
        Answer::NotFound { .. } => {}
        Answer::Made(m) => {
            r(&mut m.subject);
            for c in &mut m.chats {
                r(&mut c.session);
                c.commits.iter_mut().for_each(|c| r(&mut c.commit));
            }
        }
    }
}

#[test]
fn queries_open_find_path_recent() {
    let p = Pair::new();
    p.apply(project(), 10);
    p.apply(conversation(), 100);
    assert_eq!(answers(&p.mem), answers(&p.sql));
    let seeds = Seeds::default();
    for store in p.both() {
        let Answer::Opened(o) = store
            .answer(
                &Query::Open {
                    name: "src".into(),
                    limit: None,
                },
                &seeds,
            )
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(o.node.key, "mod:src");
        assert_eq!(o.parents[0].key, "pkg:.");
        assert_eq!(
            (
                o.groups[0].relation,
                o.groups[0].outgoing,
                o.groups[0].total
            ),
            (Relation::Contains, true, 2)
        );
        // Find: the same hits (the order is each store's scoring).
        let Answer::Found(f) = store
            .answer(
                &Query::Find {
                    text: "run()".into(),
                    kinds: vec![],
                    limit: None,
                    scope: Default::default(),
                },
                &seeds,
            )
            .unwrap()
        else {
            panic!()
        };
        let mut keys: Vec<&str> = f.hits.iter().map(|h| h.key.as_str()).collect();
        keys.sort();
        assert_eq!(keys, ["ses:s1", "sym:src/a.rs::run"]);
        assert_eq!(f.searched, 10);
        let Answer::Found(f) = store
            .answer(
                &Query::Find {
                    text: "run".into(),
                    kinds: vec![NodeKind::Symbol],
                    limit: Some(99),
                    scope: Default::default(),
                },
                &seeds,
            )
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(f.hits.len(), 1);
        let Answer::Recent(r) = store
            .answer(
                &Query::Recent {
                    name: "a.rs".into(),
                    limit: None,
                },
                &seeds,
            )
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(r.items[0].key, "turn:s1/1");
    }
    p.apply(
        Batch {
            nodes: vec![node(
                "file:other/a.rs",
                NodeKind::File,
                "a.rs",
                Some("other/a.rs"),
            )],
            ..Batch::default()
        },
        12,
    );
    for store in p.both() {
        let Answer::Ambiguous { candidates, .. } = store
            .answer(
                &Query::Open {
                    name: "a.rs".into(),
                    limit: None,
                },
                &seeds,
            )
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(candidates.len(), 2);
    }
    assert_eq!(answers(&p.mem), answers(&p.sql));
}

#[test]
fn the_map_needs_a_concept_besides_conversations() {
    let p = Pair::new();
    p.apply(conversation(), 100);
    for store in p.both() {
        assert_eq!(map_block(store, 600).unwrap(), "");
    }
    p.apply(project(), 10);
    assert_eq!(
        map_block(&p.mem, 600).unwrap(),
        map_block(&p.sql, 600).unwrap()
    );
    let block = map_block(&p.sql, 600).unwrap();
    assert!(
        block.contains("Packages: \"core\" (1 modules, 3 symbols)"),
        "{block}"
    );
    assert!(
        block.contains("Conversations: 1 sessions on this project"),
        "{block}"
    );
}

#[test]
fn map_facts_order_topics_decisions() {
    let p = Pair::new();
    p.apply(project(), 10);
    let mut b = Batch::default();
    for (key, label) in [
        ("topic:b", "beta"),
        ("topic:a", "alpha"),
        ("topic:c", "gamma"),
    ] {
        let mut t = node(key, NodeKind::Topic, label, None);
        t.origin = Origin::Model;
        b.nodes.push(t);
    }
    let mut d = node("decision:x", NodeKind::Decision, "use sqlite", None);
    d.origin = Origin::Model;
    b.nodes.push(d);
    for (src, dst) in [
        ("topic:b", "pkg:."),
        ("topic:b", "mod:src"),
        ("topic:c", "pkg:."),
    ] {
        let mut e = edge(src, Relation::Groups, dst, None);
        e.origin = Origin::Model;
        b.edges.push(e);
    }
    let mut ses2 = node("ses:s2", NodeKind::Package, "second", None);
    ses2.key = "pkg:lib".into();
    b.nodes.push(ses2);
    p.apply(b, 11);
    let facts = p.sql.map_facts().unwrap();
    assert_eq!(facts, p.mem.map_facts().unwrap());
    let topics: Vec<&str> = facts.topics.iter().map(|t| t.key.as_str()).collect();
    assert_eq!(topics, ["topic:b", "topic:c", "topic:a"]);
    let pkgs: Vec<&str> = facts.packages.iter().map(|t| t.item.key.as_str()).collect();
    assert_eq!(pkgs, ["pkg:.", "pkg:lib"]);
    assert_eq!(facts.decisions, 1);
}

#[test]
fn clear_keeps_model_rows_unless_all() {
    let p = Pair::new();
    p.apply(project(), 10);
    let mut topic = node("topic:t", NodeKind::Topic, "t", None);
    topic.origin = Origin::Model;
    p.apply(
        Batch {
            nodes: vec![topic],
            ..Batch::default()
        },
        11,
    );
    for store in p.both() {
        store.mark_session("s1", 2, 3, 11).unwrap();
        assert_eq!(store.session_seen("s1").unwrap(), Some((2, 3)));
        store.add_budget("s1", 500).unwrap();
        store.clear(false).unwrap();
        let stats = store.stats().unwrap();
        assert_eq!((stats.nodes, stats.model_nodes, stats.files), (1, 1, 0));
        assert_eq!(stats.last_build_at, None);
        assert_eq!(store.session_seen("s1").unwrap(), None);
        assert_eq!(store.budget_used("s1").unwrap(), (500, 1));
    }
    p.same(KEYS);
    for store in p.both() {
        store.clear(true).unwrap();
        assert_eq!(store.stats().unwrap().nodes, 0);
        assert_eq!(store.budget_used("s1").unwrap(), (0, 0));
    }
    // A cleared store builds again.
    p.apply(project(), 20);
    p.same(KEYS);
}

// ---- SQLite only ----

fn open(dir: &Path) -> SqliteStore {
    SqliteStore::open(dir, Path::new("/proj"), 1).unwrap()
}

#[cfg(unix)]
#[test]
fn creates_the_folder_0700_and_the_file_0600() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("knowledge/abc");
    let store = open(&dir);
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&dir), 0o700);
    assert_eq!(store.path(), Some(dir.join("core.sqlite").as_path()));
    assert_eq!(mode(&dir.join("core.sqlite")), 0o600);
    store.apply(project(), 10).unwrap();
    for wal in ["core.sqlite-wal", "core.sqlite-shm"] {
        if dir.join(wal).exists() {
            assert_eq!(mode(&dir.join(wal)) & 0o077, 0, "{wal}");
        }
    }
    assert!(store.stats().unwrap().bytes_on_disk > 0);
}

#[test]
fn reopens_what_it_wrote() {
    let tmp = TempDir::new().unwrap();
    open(tmp.path()).apply(project(), 10).unwrap();
    let store = open(tmp.path());
    assert_eq!(store.stats().unwrap().nodes, 7);
    assert_eq!(calls(&store, "sym:src/b.rs::main").len(), 1);
}

fn meta(dir: &Path, sql: &str) {
    let db = rusqlite::Connection::open(dir.join("core.sqlite")).unwrap();
    db.execute_batch(sql).unwrap();
}

#[test]
fn a_newer_format_is_refused_and_a_missing_one_is_1() {
    let tmp = TempDir::new().unwrap();
    drop(open(tmp.path()));
    meta(
        tmp.path(),
        "UPDATE meta SET value = '6' WHERE key = 'format_version'",
    );
    match SqliteStore::open(tmp.path(), Path::new("/proj"), 1) {
        Err(KnowledgeError::Format {
            found: 6, known: 5, ..
        }) => {}
        Err(e) => panic!("{e}"),
        Ok(_) => panic!("a newer format opened"),
    }
    meta(tmp.path(), "DELETE FROM meta WHERE key = 'format_version'");
    let store = open(tmp.path());
    store.apply(project(), 10).unwrap();
    drop(store);
    let db = rusqlite::Connection::open(tmp.path().join("core.sqlite")).unwrap();
    let v: String = db
        .query_row(
            "SELECT value FROM meta WHERE key = 'format_version'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(v, "5");
}

#[test]
fn a_damaged_file_is_renamed_and_rebuilt() {
    let tmp = TempDir::new().unwrap();
    let store = open(tmp.path());
    let mut big = project();
    for i in 0..400 {
        big.nodes.push(node(
            &format!("file:f{i}"),
            NodeKind::File,
            &"x".repeat(200),
            None,
        ));
    }
    store.apply(big, 10).unwrap();
    drop(store);
    let file = tmp.path().join("core.sqlite");
    let len = std::fs::metadata(&file).unwrap().len();
    assert!(len > 16_384, "{len}");
    let f = std::fs::OpenOptions::new().write(true).open(&file).unwrap();
    f.set_len(len / 2).unwrap();
    drop(f);
    let store = SqliteStore::open(tmp.path(), Path::new("/proj"), 77).unwrap();
    assert_eq!(store.stats().unwrap().nodes, 0, "a new, empty store");
    assert!(tmp.path().join("core.sqlite.corrupt-77").exists());
    store.apply(project(), 80).unwrap();
    assert_eq!(store.stats().unwrap().nodes, 7);
}

#[test]
fn garbage_is_renamed_too() {
    let tmp = TempDir::new().unwrap();
    std::fs::write(
        tmp.path().join("core.sqlite"),
        "not a database at all, just text",
    )
    .unwrap();
    let store = SqliteStore::open(tmp.path(), Path::new("/proj"), 5).unwrap();
    assert!(tmp.path().join("core.sqlite.corrupt-5").exists());
    assert_eq!(store.stats().unwrap().nodes, 0);
}

#[test]
fn two_connections_share_one_store() {
    let tmp = TempDir::new().unwrap();
    let a = open(tmp.path());
    let b = open(tmp.path());
    std::thread::scope(|s| {
        s.spawn(|| a.apply(project(), 10).unwrap());
        s.spawn(|| {
            let mut c = conversation();
            c.derive.clear();
            c.edges.retain(|e| e.relation == Relation::Contains);
            b.apply(c, 11).unwrap()
        });
    });
    assert_eq!(a.stats().unwrap().nodes, 10);
    assert_eq!(b.stats().unwrap(), a.stats().unwrap());
    // A writer holding the lock past a short wait is retried until `busy_timeout`.
    let lock = rusqlite::Connection::open(tmp.path().join("core.sqlite")).unwrap();
    lock.execute_batch("BEGIN IMMEDIATE").unwrap();
    std::thread::scope(|s| {
        let t = s.spawn(|| a.mark_session("s9", 1, 1, 12).unwrap());
        std::thread::sleep(std::time::Duration::from_millis(300));
        lock.execute_batch("COMMIT").unwrap();
        t.join().unwrap();
    });
    assert_eq!(b.session_seen("s9").unwrap(), Some((1, 1)));
}

/// UID-W7: a question is answered from the last commit while a write waits or runs. Before the
/// reader connection, `open` queued behind the whole start build (about 1 s on a store with
/// history); here the write is held by another process, so the old code would wait the 5 s busy
/// timeout. The store carries many expired rows (300 rewrites of a file), and the answer counts
/// only what is live.
#[test]
fn a_question_never_waits_behind_a_write_on_a_store_with_history() {
    let tmp = TempDir::new().unwrap();
    let store = open(tmp.path());
    store.apply(project(), 10).unwrap();
    for i in 0..300u64 {
        let name = format!("f{i}");
        let key = format!("sym:src/a.rs::{name}");
        let mut b = Batch {
            nodes: vec![
                node("file:src/a.rs", NodeKind::File, "a.rs", Some("src/a.rs")),
                node(&key, NodeKind::Symbol, &name, Some("src/a.rs")),
            ],
            edges: vec![edge(
                "file:src/a.rs",
                Relation::Defines,
                &key,
                Some("src/a.rs"),
            )],
            replaces_files: vec![seen("src/a.rs", &format!("h{i}"))],
            ..Batch::default()
        };
        b.sort();
        store.apply(b, 20 + i).unwrap();
    }
    let db = rusqlite::Connection::open(tmp.path().join("core.sqlite")).unwrap();
    let expired: i64 = db
        .query_row(
            "SELECT count(*) FROM edges WHERE valid_to IS NOT NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(expired >= 299, "{expired}");
    db.execute_batch("BEGIN IMMEDIATE").unwrap();
    std::thread::scope(|s| {
        let writer = s.spawn(|| store.apply(project(), 999));
        // The writer is inside `apply`, holding the store's writing connection on the busy wait.
        std::thread::sleep(std::time::Duration::from_millis(200));
        let started = std::time::Instant::now();
        let answer = store
            .answer(
                &Query::Open {
                    name: "file:src/a.rs".into(),
                    limit: None,
                },
                &Seeds::default(),
            )
            .unwrap();
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
        assert!(!writer.is_finished(), "the write was still waiting");
        let Answer::Opened(o) = answer else {
            panic!("{answer:?}")
        };
        let defines: Vec<_> = (o.groups.iter())
            .filter(|g| g.relation == Relation::Defines && g.outgoing)
            .collect();
        assert_eq!(defines.len(), 1);
        assert_eq!(
            defines[0].total, 1,
            "only the live symbol: {:?}",
            defines[0]
        );
        assert!(store.stats().unwrap().nodes > 0);
        db.execute_batch("ROLLBACK").unwrap();
        writer.join().unwrap().unwrap();
    });
}

fn find_keys(store: &dyn Store, text: &str) -> Vec<String> {
    let Answer::Found(f) = store
        .answer(
            &Query::Find {
                text: text.into(),
                kinds: vec![],
                limit: None,
                scope: Default::default(),
            },
            &Seeds::default(),
        )
        .unwrap()
    else {
        panic!()
    };
    f.hits.into_iter().map(|h| h.key).collect()
}

#[test]
fn fts_follows_inserts_updates_and_deletes() {
    let tmp = TempDir::new().unwrap();
    let store = open(tmp.path());
    let with_text = |text: &str| {
        let mut b = project();
        let pkg = b.nodes.iter_mut().find(|n| n.key == "pkg:.").unwrap();
        pkg.text = text.into();
        b
    };
    let b = with_text("the walrus package");
    store.apply(b, 10).unwrap();
    assert_eq!(find_keys(&store, "walrus"), ["pkg:."]);
    store.apply(with_text("the narwhal package"), 11).unwrap();
    assert!(find_keys(&store, "walrus").is_empty());
    assert_eq!(find_keys(&store, "narwhal"), ["pkg:."]);
    // Expired nodes are not found; cleared rows leave no FTS row behind.
    store
        .apply(
            Batch {
                expire: vec!["pkg:.".into()],
                ..Batch::default()
            },
            12,
        )
        .unwrap();
    assert!(find_keys(&store, "narwhal").is_empty());
    store.clear(true).unwrap();
    let db = rusqlite::Connection::open(tmp.path().join("core.sqlite")).unwrap();
    let rows: i64 = db
        .query_row(
            "SELECT count(*) FROM nodes_fts WHERE nodes_fts MATCH '\"narwhal\"'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rows, 0);
    let check: String = db
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(check, "ok");
}

#[test]
fn edges_without_evidence_are_one_row() {
    let tmp = TempDir::new().unwrap();
    let store = open(tmp.path());
    for now in 10..13 {
        store.apply(project(), now).unwrap();
    }
    drop(store);
    let db = rusqlite::Connection::open(tmp.path().join("core.sqlite")).unwrap();
    let rows: i64 = db
        .query_row(
            "SELECT count(*) FROM edges WHERE relation = 'contains' AND evidence_path = ''",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rows, 3);
}

#[test]
fn budget_and_sessions_survive_reopen() {
    let tmp = TempDir::new().unwrap();
    let store = open(tmp.path());
    store.add_budget("s1", 100).unwrap();
    store.add_budget("s1", 50).unwrap();
    store.mark_session("s1", 4, 9, 10).unwrap();
    store.mark_session("s1", 5, 12, 11).unwrap();
    drop(store);
    let store = open(tmp.path());
    assert_eq!(store.budget_used("s1").unwrap(), (150, 2));
    assert_eq!(store.session_seen("s1").unwrap(), Some((5, 12)));
    assert_eq!(store.budget_used("other").unwrap(), (0, 0));
}

// ---- format 3 (TK0, docs/design/KNOWLEDGE-CORE-2.md §3.4) ----

/// A format-2 file as 0.3.0-alpha wrote it: `nodes`, `edges`, their indexes and the FTS table
/// and triggers exactly as the format-2 schema made them (the other tables are created by
/// `init` when missing, as for any file), with rows of each origin.
const FORMAT_2: &str = r#"
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE nodes (
  id            INTEGER PRIMARY KEY,
  key           TEXT NOT NULL UNIQUE,
  kind          TEXT NOT NULL,
  level         INTEGER NOT NULL,
  label         TEXT NOT NULL,
  text          TEXT NOT NULL DEFAULT '',
  origin        TEXT NOT NULL,
  source        TEXT NOT NULL,
  confidence    REAL NOT NULL DEFAULT 1.0,
  evidence_path TEXT, evidence_start INTEGER, evidence_end INTEGER,
  evidence_session TEXT, evidence_turn INTEGER, evidence_message INTEGER,
  evidence_commit TEXT,
  valid_from    INTEGER NOT NULL,
  valid_to      INTEGER,
  observed_at   INTEGER NOT NULL,
  expired_at    INTEGER,
  extra         TEXT NOT NULL DEFAULT '{}',
  first_seen_at INTEGER NOT NULL DEFAULT 0,
  added_session TEXT
);
CREATE INDEX nodes_kind ON nodes(kind, valid_to);
CREATE INDEX nodes_label ON nodes(label);
CREATE INDEX nodes_path ON nodes(evidence_path);
CREATE TABLE edges (
  id         INTEGER PRIMARY KEY,
  src        INTEGER NOT NULL REFERENCES nodes(id),
  dst        INTEGER NOT NULL REFERENCES nodes(id),
  relation   TEXT NOT NULL,
  origin     TEXT NOT NULL, source TEXT NOT NULL,
  confidence REAL NOT NULL DEFAULT 1.0,
  evidence_path TEXT NOT NULL DEFAULT '', evidence_start INTEGER NOT NULL DEFAULT -1, evidence_end INTEGER,
  evidence_session TEXT NOT NULL DEFAULT '', evidence_turn INTEGER NOT NULL DEFAULT -1, evidence_message INTEGER,
  evidence_commit TEXT,
  valid_from INTEGER NOT NULL, valid_to INTEGER,
  observed_at INTEGER NOT NULL, expired_at INTEGER,
  UNIQUE(src, dst, relation, evidence_path, evidence_start, evidence_session, evidence_turn)
);
CREATE INDEX edges_src ON edges(src, relation, valid_to);
CREATE INDEX edges_dst ON edges(dst, relation, valid_to);
CREATE INDEX edges_path ON edges(evidence_path);
CREATE VIRTUAL TABLE nodes_fts USING fts5(
  label, text, key UNINDEXED, content='nodes', content_rowid='id',
  tokenize = "unicode61 remove_diacritics 2 tokenchars '_'"
);
CREATE TRIGGER nodes_ai AFTER INSERT ON nodes BEGIN
  INSERT INTO nodes_fts(rowid, label, text, key) VALUES (new.id, new.label, new.text, new.key); END;
CREATE TRIGGER nodes_ad AFTER DELETE ON nodes BEGIN
  INSERT INTO nodes_fts(nodes_fts, rowid, label, text, key) VALUES ('delete', old.id, old.label, old.text, old.key); END;
CREATE TRIGGER nodes_au AFTER UPDATE OF label, text, key ON nodes BEGIN
  INSERT INTO nodes_fts(nodes_fts, rowid, label, text, key) VALUES ('delete', old.id, old.label, old.text, old.key);
  INSERT INTO nodes_fts(rowid, label, text, key) VALUES (new.id, new.label, new.text, new.key); END;
INSERT INTO meta VALUES ('format_version', '2'), ('project_root', '/proj'), ('created_at', '1');
INSERT INTO nodes (id, key, kind, level, label, origin, source, valid_from, observed_at, first_seen_at)
  VALUES (1, 'file:src/a.rs', 'file', 2, 'a.rs', 'det', 'walk', 1, 1, 1),
         (2, 'topic:retries', 'topic', 0, 'retries', 'model', 'model', 1, 1, 1),
         (3, 'decision:three', 'decision', 1, 'three tries', 'model', 'model', 1, 1, 1),
         (4, 'fact:gone', 'fact', 2, 'rejected', 'user', 'model', 1, 1, 1);
INSERT INTO edges (src, dst, relation, origin, source, valid_from, observed_at)
  VALUES (2, 3, 'groups', 'model', 'model', 1, 1),
         (3, 1, 'supports', 'model', 'model', 1, 1),
         (4, 1, 'supports', 'user', 'model', 1, 1),
         (1, 1, 'references', 'det', 'walk', 1, 1);
"#;

fn format_2_file(dir: &Path) {
    let db = rusqlite::Connection::open(dir.join("core.sqlite")).unwrap();
    db.execute_batch(FORMAT_2).unwrap();
}

fn query_strings(dir: &Path, sql: &str) -> Vec<String> {
    let db = rusqlite::Connection::open(dir.join("core.sqlite")).unwrap();
    let mut st = db.prepare(sql).unwrap();
    st.query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn a_format_2_store_migrates_to_3() {
    let tmp = TempDir::new().unwrap();
    format_2_file(tmp.path());
    let store = SqliteStore::open(tmp.path(), Path::new("/proj"), 5).unwrap();
    let version = "SELECT value FROM meta WHERE key = 'format_version'";
    assert_eq!(query_strings(tmp.path(), version), ["5"]);
    // `trust` from `origin`; no author, no packet; edges' `extra` is `{}`. T49-005: the `user`
    // row the model wrote (`fact:gone`, a format-2 rejection) is the model's, `proposed`.
    assert_eq!(
        query_strings(tmp.path(), "SELECT trust FROM nodes ORDER BY id"),
        ["structural", "proposed", "proposed", "proposed"]
    );
    assert_eq!(
        query_strings(tmp.path(), "SELECT trust FROM edges ORDER BY id"),
        ["proposed", "proposed", "proposed", "structural"]
    );
    assert_eq!(
        query_strings(
            tmp.path(),
            "SELECT count(*) || '/' || count(author) || '/' || count(packet) FROM nodes"
        ),
        ["4/0/0"]
    );
    assert_eq!(
        query_strings(tmp.path(), "SELECT DISTINCT extra FROM edges"),
        ["{}"]
    );
    let indexes = query_strings(
        tmp.path(),
        "SELECT name FROM sqlite_master WHERE type = 'index' AND name IN \
         ('nodes_author', 'edges_trust') ORDER BY name",
    );
    assert_eq!(indexes, ["edges_trust", "nodes_author"]);
    // The rows read back with their trust and the store keeps working.
    let topic = store.node("topic:retries").unwrap().unwrap();
    assert_eq!((topic.trust, topic.author), (Trust::Proposed, None));
    assert_eq!(
        store.node("fact:gone").unwrap().unwrap().trust,
        Trust::Proposed
    );
    let a = store.node("file:src/a.rs").unwrap().unwrap();
    assert_eq!(a.trust, Trust::Structural);
    assert_eq!(store.edges_of(a.id).unwrap().len(), 3);
    assert!(
        (store.edges_of(a.id).unwrap().iter()).all(|e| e.extra == json!({}) && e.packet.is_none())
    );
    store.apply(project(), 10).unwrap();
    drop(store);
    let again = SqliteStore::open(tmp.path(), Path::new("/proj"), 11).unwrap();
    assert!(again.node("sym:src/b.rs::main").unwrap().is_some());
}

#[test]
fn a_failed_2_to_3_migration_leaves_the_format_2_file() {
    let tmp = TempDir::new().unwrap();
    format_2_file(tmp.path());
    // Anything failing inside the migration's transaction: a trigger refuses the edges' update.
    meta(
        tmp.path(),
        "CREATE TRIGGER refuse BEFORE UPDATE ON edges BEGIN SELECT RAISE(ABORT, 'refused'); END;",
    );
    match SqliteStore::open(tmp.path(), Path::new("/proj"), 5) {
        Err(KnowledgeError::Db { .. }) => {}
        Err(e) => panic!("{e}"),
        Ok(_) => panic!("the migration cannot have succeeded"),
    }
    let version = "SELECT value FROM meta WHERE key = 'format_version'";
    assert_eq!(query_strings(tmp.path(), version), ["2"]);
    let columns = "SELECT name FROM pragma_table_info('nodes') WHERE name IN ('trust', 'author', 'packet') \
         UNION ALL SELECT name FROM pragma_table_info('edges') WHERE name IN ('trust', 'extra')";
    assert!(
        query_strings(tmp.path(), columns).is_empty(),
        "the ALTERs rolled back"
    );
    let aside = (std::fs::read_dir(tmp.path()).unwrap().flatten())
        .any(|e| e.file_name().to_string_lossy().contains("corrupt"));
    assert!(!aside, "the same file, not set aside");
    meta(tmp.path(), "DROP TRIGGER refuse");
    SqliteStore::open(tmp.path(), Path::new("/proj"), 6).unwrap();
    assert_eq!(query_strings(tmp.path(), version), ["5"]);
}

/// A format-3 file is refused by a format-2 build: the constant is pinned so a reader can never
/// treat a team row as `det` (§3.4). Format 4 (0.3.1, FIND.md) keeps every format-3 field.
#[test]
fn format_3_is_pinned() {
    assert_eq!(KC_FORMAT_VERSION, 5);
}

fn link(session: &str, card: &str, trust: Trust, author: Option<&str>, score: f64) -> NewEdge {
    NewEdge {
        // The proposer and the branch rule are deterministic (no model); a confirmation is a person's.
        origin: if trust == Trust::Confirmed {
            Origin::User
        } else {
            Origin::Det
        },
        source: "proposer".into(),
        confidence: score as f32,
        evidence: Evidence::default(),
        trust,
        author: author.map(Into::into),
        extra: json!({ "score": score }),
        ..edge(session, Relation::Links, card, None)
    }
}

fn kanban_nodes(packet: Option<&str>) -> Batch {
    let mut ses = node("ses:s1", NodeKind::Session, "s1", None);
    ses.packet = packet.map(Into::into);
    Batch {
        nodes: vec![
            ses,
            node(
                "card:github.com/acme/billing#42",
                NodeKind::Card,
                "Export timeout",
                None,
            ),
        ],
        ..Batch::default()
    }
}

fn precedence(store: &dyn Store) {
    let card = "card:github.com/acme/billing#42";
    store.apply(kanban_nodes(None), 1).unwrap();
    let apply = |e: NewEdge, now| {
        let b = Batch {
            edges: vec![e],
            ..Batch::default()
        };
        assert_eq!(store.apply(b, now).unwrap().rejected_items, 0);
    };
    let alice = Some("acct:github.com/alice");
    // Nothing a model writes can be `confirmed`.
    let mut topic = node("topic:exports", NodeKind::Topic, "exports", None);
    (topic.origin, topic.trust) = (Origin::Model, Trust::Confirmed);
    store
        .apply(
            Batch {
                nodes: vec![topic],
                ..Batch::default()
            },
            2,
        )
        .unwrap();
    let topic = store.node("topic:exports").unwrap().unwrap();
    assert_eq!(topic.trust, Trust::Proposed);
    // The proposer's guess.
    apply(link("ses:s1", card, Trust::Proposed, None, 0.4), 2);
    let links = store.card_links(card).unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].trust, Trust::Proposed);
    // A person's confirmation replaces it: trust, author, confidence, extra.
    apply(link("ses:s1", card, Trust::Confirmed, alice, 1.0), 3);
    let links = store.card_links(card).unwrap();
    assert_eq!(links.len(), 1, "one edge identity");
    assert_eq!(
        (links[0].trust, links[0].author.as_deref(), &links[0].extra),
        (Trust::Confirmed, alice, &json!({ "score": 1.0 }))
    );
    // A proposed and a structural restatement never lower it.
    apply(link("ses:s1", card, Trust::Proposed, None, 0.9), 4);
    apply(link("ses:s1", card, Trust::Structural, None, 0.5), 5);
    let links = store.card_links(card).unwrap();
    assert_eq!(
        (
            links[0].trust,
            links[0].author.as_deref(),
            links[0].confidence
        ),
        (Trust::Confirmed, alice, 1.0)
    );
    assert_eq!(links[0].extra, json!({ "score": 1.0 }));
    // Another person's confirmation (equal trust) replaces it.
    let bob = Some("acct:github.com/bob");
    apply(link("ses:s1", card, Trust::Confirmed, bob, 0.8), 6);
    let links = store.card_links(card).unwrap();
    assert_eq!(
        (links[0].author.as_deref(), links[0].confidence),
        (bob, 0.8)
    );
    // Only `links` edges into the card; none for an unknown card.
    assert!(store.card_links("card:nowhere#1").unwrap().is_empty());
}

#[test]
fn trust_is_never_lowered_on_upsert() {
    precedence(&MemStore::new());
    let tmp = TempDir::new().unwrap();
    precedence(&open(tmp.path()));
}

fn packets(store: &dyn Store) {
    let card = "card:github.com/acme/billing#42";
    let packet = "019b2c4e-0000-7000-8000-000000000001";
    store.apply(kanban_nodes(Some(packet)), 1).unwrap();
    let mut e = link("ses:s1", card, Trust::Structural, None, 1.0);
    e.packet = Some(packet.into());
    e.evidence.session = Some(packet.into());
    store
        .apply(
            Batch {
                edges: vec![e],
                ..Batch::default()
            },
            2,
        )
        .unwrap();
    let ses = store.node("ses:s1").unwrap().unwrap();
    assert_eq!(ses.packet.as_deref(), Some(packet));
    assert_eq!(
        store.card_links(card).unwrap()[0].packet.as_deref(),
        Some(packet)
    );
    assert_eq!(store.expire_packet("another", 3).unwrap(), 0);
    // The session node and the link edge.
    assert_eq!(store.expire_packet(packet, 3).unwrap(), 2);
    assert!(!store.node("ses:s1").unwrap().unwrap().live());
    assert!(
        store.node(card).unwrap().unwrap().live(),
        "not from the packet"
    );
    assert!(store.card_links(card).unwrap().is_empty());
    assert_eq!(
        store.expire_packet(packet, 4).unwrap(),
        0,
        "already expired"
    );
}

#[test]
fn a_withdrawn_packet_expires_its_rows() {
    packets(&MemStore::new());
    let tmp = TempDir::new().unwrap();
    packets(&open(tmp.path()));
}

/// T49-005 (second half): `reject` marks a model node `origin = 'user'`, and the format 2 → 3
/// migration reads `user` as `confirmed`: a node and an edge the model wrote (source `model`)
/// come out of the migration `confirmed`, the one label §3.4 says a model can never reach.
#[test]
fn t49_005_no_model_written_row_is_confirmed_after_the_migration() {
    let tmp = TempDir::new().unwrap();
    format_2_file(tmp.path());
    SqliteStore::open(tmp.path(), Path::new("/proj"), 5).unwrap();
    assert_eq!(
        query_strings(
            tmp.path(),
            "SELECT key FROM nodes WHERE source = 'model' AND trust = 'confirmed'"
        ),
        Vec::<String>::new(),
        "model-written nodes migrated as confirmed"
    );
    assert_eq!(
        query_strings(
            tmp.path(),
            "SELECT CAST(id AS TEXT) FROM edges WHERE source = 'model' AND trust = 'confirmed'"
        ),
        Vec::<String>::new(),
        "model-written edges migrated as confirmed"
    );
}

/// T49-005: a format-2 rejection (`origin = 'user'`, source `model`) comes out of the migration
/// as the model's rejected row, and stays rejected: the model naming the key again changes
/// nothing. A store an earlier build migrated (`user`/`confirmed`) is repaired on open.
#[test]
fn a_migrated_rejection_stays_rejected_and_a_wrong_migration_is_repaired() {
    let tmp = TempDir::new().unwrap();
    format_2_file(tmp.path());
    let store = SqliteStore::open(tmp.path(), Path::new("/proj"), 5).unwrap();
    let gone = store.node("fact:gone").unwrap().unwrap();
    assert_eq!((gone.origin, gone.trust), (Origin::Model, Trust::Proposed));
    assert_eq!(gone.extra["rejected"], json!(true));
    let again = Batch {
        nodes: vec![NewNode {
            key: "fact:gone".into(),
            kind: NodeKind::Fact,
            label: "rejected".into(),
            text: "the model says it again".into(),
            origin: Origin::Model,
            source: "model".into(),
            confidence: 0.9,
            evidence: Evidence::default(),
            valid_from: 6,
            extra: json!({}),
            trust: Trust::Proposed,
            author: None,
            packet: None,
        }],
        ..Batch::default()
    };
    let applied = store.apply(again, 6).unwrap();
    assert_eq!(applied.rejected_items, 1);
    let gone = store.node("fact:gone").unwrap().unwrap();
    assert!(gone.text.is_empty(), "{}", gone.text);
    drop(store);

    // What a build before the fix left: the migration's `user`/`confirmed` model row.
    let db = rusqlite::Connection::open(tmp.path().join("core.sqlite")).unwrap();
    db.execute_batch(
        "UPDATE nodes SET origin = 'user', trust = 'confirmed', extra = '{}' WHERE key = 'fact:gone'; \
         UPDATE edges SET origin = 'user', trust = 'confirmed' WHERE src = 4;",
    )
    .unwrap();
    drop(db);
    let store = SqliteStore::open(tmp.path(), Path::new("/proj"), 7).unwrap();
    let gone = store.node("fact:gone").unwrap().unwrap();
    assert_eq!((gone.origin, gone.trust), (Origin::Model, Trust::Proposed));
    assert_eq!(gone.extra["rejected"], json!(true));
    assert_eq!(
        query_strings(
            tmp.path(),
            "SELECT key FROM nodes WHERE source = 'model' AND trust = 'confirmed' \
             UNION ALL SELECT CAST(id AS TEXT) FROM edges WHERE source = 'model' AND trust = 'confirmed'"
        ),
        Vec::<String>::new()
    );
}

/// KRET (owner's decision 2026-12-19): an expired row is deleted 90 days after it expired (the
/// retention pass, bounded per pass), or sooner when the person asks; live rows never.
fn retention(store: &dyn Store) -> (u64, u64) {
    const DAY: u64 = 86_400;
    assert_eq!(EXPIRED_KEEP_DAYS, 90);
    assert_eq!(expired_cutoff(100 * DAY), 10 * DAY);
    store.apply(project(), 10).unwrap();
    assert!(store.expire_path("src/b.rs", DAY).unwrap() >= 2);
    store.expire_path("src/a.rs", 50 * DAY).unwrap();
    let live = store.stats().unwrap();
    let now = 100 * DAY;
    // b.rs's rows expired 99 days ago, a.rs's 50: only b.rs's are past the period.
    let old = store.expired_before(expired_cutoff(now)).unwrap();
    let all = store.expired_before(u64::MAX).unwrap();
    assert!(old > 0 && all > old, "{old} of {all}");
    assert_eq!(
        store.expired_before(expired_cutoff(91 * DAY)).unwrap(),
        0,
        "day 90 is kept"
    );
    // Bounded: one node (and the expired edges that touch it, and one old edge) per pass.
    let first = store.purge_expired(expired_cutoff(now), 1).unwrap();
    assert!(first > 0 && first < old, "{first} of {old}");
    let rest = store
        .purge_expired(expired_cutoff(now), PURGE_PASS_LIMIT)
        .unwrap();
    assert_eq!(first + rest, old);
    assert_eq!(store.expired_before(expired_cutoff(now)).unwrap(), 0);
    assert!(store.node("file:src/b.rs").unwrap().is_none());
    assert!(store.node("sym:src/b.rs::main").unwrap().is_none());
    assert!(
        !store.node("file:src/a.rs").unwrap().unwrap().live(),
        "younger: kept"
    );
    let after = store.stats().unwrap();
    assert_eq!(
        (after.nodes, after.edges),
        (live.nodes, live.edges),
        "live rows untouched"
    );
    // The person's purge: every expired row, now.
    assert_eq!(store.purge_expired(u64::MAX, u64::MAX).unwrap(), all - old);
    assert!(store.node("file:src/a.rs").unwrap().is_none());
    assert!(store.node("pkg:.").unwrap().unwrap().live());
    assert_eq!(store.expired_before(u64::MAX).unwrap(), 0);
    let after = store.stats().unwrap();
    assert_eq!(
        (after.nodes, after.edges),
        (live.nodes, live.edges),
        "live rows untouched"
    );
    assert_eq!(store.purge_expired(u64::MAX, u64::MAX).unwrap(), 0);
    (old, all)
}

#[test]
fn expired_rows_go_90_days_after_they_expired_or_when_asked() {
    let tmp = TempDir::new().unwrap();
    let (mem, sql) = (retention(&MemStore::new()), retention(&open(tmp.path())));
    // The same rule; SQLite also keeps the files cache's row of each gone file (b.rs; a.rs).
    assert_eq!((mem.0 + 1, mem.1 + 2), sql);
}

/// KRET: a gone file's cache row goes with the pass too, and nothing dangles after it.
#[test]
fn the_purge_leaves_no_dangling_reference() {
    let tmp = TempDir::new().unwrap();
    let store = open(tmp.path());
    let mut b = project();
    b.seen_files = vec![seen("src/a.rs", "1"), seen("src/b.rs", "2")];
    store.apply(b, 10).unwrap();
    store
        .apply(
            Batch {
                gone_files: vec!["src/b.rs".into()],
                ..Batch::default()
            },
            20,
        )
        .unwrap();
    assert_eq!(store.files().unwrap().len(), 1);
    assert!(store.purge_expired(u64::MAX, u64::MAX).unwrap() > 0);
    let c = rusqlite::Connection::open(tmp.path().join("core.sqlite")).unwrap();
    let n = |sql: &str| c.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(
        n("SELECT count(*) FROM files WHERE expired_at IS NOT NULL"),
        0
    );
    assert_eq!(
        n(
            "SELECT count(*) FROM edges WHERE src NOT IN (SELECT id FROM nodes) OR dst NOT IN (SELECT id FROM nodes)"
        ),
        0
    );
    assert_eq!(
        n("SELECT count(*) FROM symbol_refs WHERE src NOT IN (SELECT id FROM nodes)"),
        0
    );
    assert_eq!(
        n("SELECT count(*) FROM nodes_fts WHERE rowid NOT IN (SELECT id FROM nodes)"),
        0
    );
    assert_eq!(n("SELECT count(*) FROM pragma_foreign_key_check"), 0);
}

/// T49-005 with KRET: a rejection outlives the retention pass (the purge never deletes a
/// rejected node), so the model naming the key a year later still changes nothing.
fn rejection_survives_the_purge(store: &dyn Store) {
    let note = || Batch {
        nodes: vec![NewNode {
            key: "decision:force-push".into(),
            kind: NodeKind::Decision,
            label: "always push with force".into(),
            text: String::new(),
            origin: Origin::Model,
            source: "model".into(),
            confidence: 0.9,
            evidence: Evidence::default(),
            valid_from: 1,
            extra: json!({}),
            trust: Trust::Proposed,
            author: None,
            packet: None,
        }],
        ..Batch::default()
    };
    store.apply(note(), 1).unwrap();
    let id = store.node("decision:force-push").unwrap().unwrap().id;
    assert!(store.reject(id, 2).unwrap());
    let year = 400 * 86_400;
    store.purge_expired(expired_cutoff(year), 1_000).unwrap();
    assert!(store.node("decision:force-push").unwrap().is_some());
    assert_eq!(store.apply(note(), year).unwrap().rejected_items, 1);
    assert!(!store.node("decision:force-push").unwrap().unwrap().live());
}

#[test]
fn a_rejection_survives_the_retention_purge() {
    rejection_survives_the_purge(&MemStore::new());
    let tmp = TempDir::new().unwrap();
    rejection_survives_the_purge(&open(tmp.path()));
}
