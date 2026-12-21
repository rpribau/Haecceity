//! KC0b: `MemStore`, the double every package tests against, follows the `Store` contract.

use hae_knowledge::*;
use serde_json::json;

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

/// A package `core` with module `src`, files `src/a.rs` (symbols `run`, `helper`) and `src/b.rs`.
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
            UnresolvedRef {
                src_key: "sym:src/b.rs::main".into(),
                name: "run".into(),
                relation: Relation::Calls,
                start: 2,
                end: 2,
            },
            UnresolvedRef {
                src_key: "sym:src/a.rs::run".into(),
                name: "helper".into(),
                relation: Relation::Calls,
                start: 5,
                end: 5,
            },
        ],
        replaces_files: vec![seen("src/a.rs", "h1"), seen("src/b.rs", "h2")],
        ..Batch::default()
    };
    b.sort();
    b
}

fn calls(store: &MemStore, key: &str) -> Vec<(String, f32)> {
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
    let store = MemStore::new();
    let first = store.apply(project(), 10).unwrap();
    assert_eq!(first.inserted, 7 + 6, "{first:?}"); // resolved edges count in resolved_refs
    assert_eq!(first.resolved_refs, 2);
    let before = store.stats().unwrap();
    let again = store.apply(project(), 11).unwrap();
    assert_eq!(again.inserted, 0, "{again:?}");
    assert_eq!(store.stats().unwrap().edges, before.edges);
    assert_eq!(store.stats().unwrap().nodes, 7);
    let pkg = store.node("pkg:.").unwrap().unwrap();
    assert_eq!(
        store.edges_of(pkg.id).unwrap().len(),
        1,
        "one contains edge, not one per apply"
    );
}

#[test]
fn names_resolve_same_file_then_package() {
    let store = MemStore::new();
    store.apply(project(), 10).unwrap();
    assert_eq!(
        calls(&store, "sym:src/a.rs::run"),
        [("sym:src/a.rs::helper".to_owned(), 1.0)]
    );
    assert_eq!(
        calls(&store, "sym:src/b.rs::main"),
        [("sym:src/a.rs::run".to_owned(), 0.7)]
    );
}

#[test]
fn a_later_batch_claims_an_unresolved_name() {
    let store = MemStore::new();
    let mut b = project();
    b.refs.push(UnresolvedRef {
        src_key: "sym:src/b.rs::main".into(),
        name: "later".into(),
        relation: Relation::Calls,
        start: 3,
        end: 3,
    });
    store.apply(b, 10).unwrap();
    assert_eq!(calls(&store, "sym:src/b.rs::main").len(), 1);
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
    store.apply(c, 11).unwrap();
    let got = calls(&store, "sym:src/b.rs::main");
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(got.contains(&("sym:src/c.rs::later".to_owned(), 0.7)));
}

#[test]
fn more_than_five_candidates_resolve_nowhere() {
    let store = MemStore::new();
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
    b.refs.push(UnresolvedRef {
        src_key: "sym:src/b.rs::main".into(),
        name: "new".into(),
        relation: Relation::Calls,
        start: 4,
        end: 4,
    });
    store.apply(b, 10).unwrap();
    assert_eq!(
        calls(&store, "sym:src/b.rs::main"),
        [("sym:src/a.rs::run".to_owned(), 0.7)]
    );
}

#[test]
fn replace_expires_what_the_file_no_longer_says() {
    let store = MemStore::new();
    store.apply(project(), 10).unwrap();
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
    let applied = store.apply(again, 20).unwrap();
    assert_eq!(applied.expired, 1, "{applied:?}");
    let helper = store.node("sym:src/a.rs::helper").unwrap().unwrap();
    assert_eq!((helper.valid_to, helper.expired_at), (Some(20), Some(20)));
    assert!(
        calls(&store, "sym:src/a.rs::run").is_empty(),
        "the helper call went with the file's refs"
    );
    assert!(store.node("sym:src/a.rs::run").unwrap().unwrap().live());
    assert_eq!(store.files().unwrap()[0].sha256, "h1b");
    // The file comes back: the key lives again.
    store.apply(project(), 30).unwrap();
    assert!(store.node("sym:src/a.rs::helper").unwrap().unwrap().live());
}

#[test]
fn gone_files_and_expire_path() {
    let store = MemStore::new();
    store.apply(project(), 10).unwrap();
    store
        .apply(
            Batch {
                gone_files: vec!["src/b.rs".into()],
                ..Batch::default()
            },
            20,
        )
        .unwrap();
    assert!(!store.node("sym:src/b.rs::main").unwrap().unwrap().live());
    assert_eq!(store.files().unwrap().len(), 1);
    assert_eq!(store.expire_path("src/a.rs", 21).unwrap(), 3);
    assert!(store.files().unwrap().is_empty());
}

#[test]
fn model_items_outside_the_ontology_are_rejected() {
    let store = MemStore::new();
    store.apply(project(), 10).unwrap();
    let mut file = node("file:x", NodeKind::File, "x", None);
    file.origin = Origin::Model;
    let mut fact = node("fact:f", NodeKind::Fact, "f", None);
    fact.origin = Origin::Model;
    let mut bad = edge("fact:f", Relation::Calls, "pkg:.", None);
    bad.origin = Origin::Model;
    let mut good = edge("fact:f", Relation::Supports, "sym:src/a.rs::run", None);
    good.origin = Origin::Model;
    let dangling = edge("fact:f", Relation::Supports, "nope", None);
    let applied = store
        .apply(
            Batch {
                nodes: vec![file, fact],
                edges: vec![bad, good, dangling],
                ..Batch::default()
            },
            11,
        )
        .unwrap();
    assert_eq!(applied.rejected_items, 3, "{applied:?}");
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
    assert!(
        !store.reject(pkg, 13).unwrap(),
        "a deterministic node is not rejectable"
    );
}

fn conversation(store: &MemStore) {
    let turn = |n: u32| {
        let mut t = node(
            &format!("turn:s1/{n}"),
            NodeKind::Turn,
            &format!("prompt {n}"),
            None,
        );
        t.evidence.session = Some("s1".into());
        t.valid_from = 100 + u64::from(n);
        t
    };
    let mut ses = node("ses:s1", NodeKind::Session, "fix run", None);
    ses.valid_from = 100;
    let batch = Batch {
        nodes: vec![
            node("conv:.", NodeKind::Conversations, "Conversations", None),
            ses,
            turn(1),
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
    };
    store.apply(batch, 100).unwrap();
}

#[test]
fn about_edges_are_derived_by_the_store() {
    let store = MemStore::new();
    store.apply(project(), 10).unwrap();
    conversation(&store);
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

#[test]
fn queries_open_find_path_recent() {
    let store = MemStore::new();
    store.apply(project(), 10).unwrap();
    conversation(&store);
    let seeds = Seeds::default();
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
    assert_eq!(
        (o.groups[1].relation, o.groups[1].outgoing),
        (Relation::Contains, false)
    );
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
    // Equal scores: the lower level first (the session "fix run" before the symbol).
    let keys: Vec<&str> = f.hits.iter().map(|h| h.key.as_str()).collect();
    assert_eq!(keys, ["ses:s1", "sym:src/a.rs::run"]);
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
    assert_eq!(
        store
            .answer(
                &Query::Open {
                    name: "zzz".into(),
                    limit: None
                },
                &seeds
            )
            .unwrap(),
        Answer::NotFound { name: "zzz".into() }
    );
    let Answer::Path(p) = store
        .answer(
            &Query::Path {
                from: "main".into(),
                to: "helper".into(),
            },
            &seeds,
        )
        .unwrap()
    else {
        panic!()
    };
    let hops: Vec<&str> = p.hops.iter().map(|(n, _, _)| n.key.as_str()).collect();
    assert_eq!(hops, ["sym:src/a.rs::run", "sym:src/a.rs::helper"]);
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
    // Two live nodes with one exact label: ambiguous.
    store
        .apply(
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
        )
        .unwrap();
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

#[test]
fn the_map_needs_a_concept_besides_conversations() {
    let store = MemStore::new();
    conversation(&store);
    assert_eq!(map_block(&store, 600).unwrap(), "");
    store.apply(project(), 10).unwrap();
    let block = map_block(&store, 600).unwrap();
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
fn clear_keeps_model_rows_unless_all() {
    let store = MemStore::new();
    store.apply(project(), 10).unwrap();
    let mut topic = node("topic:t", NodeKind::Topic, "t", None);
    topic.origin = Origin::Model;
    store
        .apply(
            Batch {
                nodes: vec![topic],
                ..Batch::default()
            },
            11,
        )
        .unwrap();
    store.mark_session("s1", 2, 3, 11).unwrap();
    store.add_budget("s1", 500).unwrap();
    store.clear(false).unwrap();
    let stats = store.stats().unwrap();
    assert_eq!((stats.nodes, stats.model_nodes, stats.files), (1, 1, 0));
    assert_eq!(store.session_seen("s1").unwrap(), None);
    assert_eq!(store.budget_used("s1").unwrap(), (500, 1));
    store.clear(true).unwrap();
    assert_eq!(store.stats().unwrap().nodes, 0);
    assert_eq!(store.budget_used("s1").unwrap(), (0, 0));
}
