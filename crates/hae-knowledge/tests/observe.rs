//! KC3: `observe()`: every `Observation` to a sorted, scrubbed, capped batch (§2.3, §10 Observe).

use hae_knowledge::*;

include!("../../hae-protocol/tests/fixtures/shapes.rs");

const SECRET: &str = "sk-planted-secret-123";

fn secrets() -> Vec<String> {
    vec![SECRET.to_owned()]
}

fn started() -> Observation {
    Observation::SessionStarted {
        session: "s1".into(),
        title: Some("Fix the parser".into()),
        project_root: "/home/me/proj".into(),
        at: 100,
    }
}

fn turn(prompt: &str) -> Observation {
    Observation::TurnStarted {
        session: "s1".into(),
        turn: 1,
        prompt: prompt.into(),
        at: 101,
    }
}

fn call() -> Observation {
    call_with(
        &["src/a.rs", "scripts/build.sh"],
        &["src/a.rs", "src/b.rs"],
        &["target/debug/x", "/etc/passwd"],
        Some(format!("cargo test --token {SECRET}")),
    )
}

fn call_with(
    paths: &[&str],
    changed: &[&str],
    refused: &[&str],
    command: Option<String>,
) -> Observation {
    let v = |l: &[&str]| l.iter().map(|p| p.to_string()).collect::<Vec<_>>();
    Observation::Call {
        session: "s1".into(),
        turn: 1,
        step: 1,
        seq: 2,
        tool: "bash".into(),
        class: "run".into(),
        paths: v(paths),
        changed: v(changed),
        refused: v(refused),
        programs: v(&["build.sh", "cargo", "<unparsed>"]),
        command,
        exit: "code 0".into(),
        is_error: false,
        at: 102,
        child: None,
    }
}

fn verdict() -> Observation {
    Observation::Verdict {
        session: "s1".into(),
        turn: 1,
        class: "verified".into(),
        summary: "tests ran and passed".into(),
        at: 103,
    }
}

fn finished() -> Observation {
    Observation::TurnFinished {
        session: "s1".into(),
        turn: 1,
        end: "completed".into(),
        answer: "Fixed the off-by-one in the parser.".into(),
        at: 104,
        prompt: "fix the parser bug".into(),
    }
}

#[test]
fn every_observation_has_a_golden_batch() {
    let all = [
        ("session_started", started()),
        ("turn_started", turn("fix the parser bug")),
        ("call", call()),
        ("verdict", verdict()),
        ("turn_finished", finished()),
        (
            "title_changed",
            Observation::TitleChanged {
                session: "s1".into(),
                title: "Parser fix".into(),
            },
        ),
        (
            "memory_changed",
            Observation::MemoryChanged {
                memory_md: "a\n§\nb".into(),
                user_md: String::new(),
                at: 105,
            },
        ),
    ];
    for (name, o) in all {
        let batch = observe(&o, &secrets());
        let mut sorted = batch.clone();
        sorted.sort();
        assert_eq!(batch, sorted, "{name}: the batch leaves sorted");
        insta::assert_json_snapshot!(name, batch);
    }
}

#[test]
fn a_planted_secret_is_scrubbed_everywhere() {
    for o in [
        turn(&format!("use key {SECRET} please")),
        call(),
        Observation::Verdict {
            session: "s1".into(),
            turn: 1,
            class: "verified".into(),
            summary: format!("printed {SECRET}"),
            at: 1,
        },
        Observation::TurnFinished {
            session: "s1".into(),
            turn: 1,
            end: "completed".into(),
            answer: format!("the key is {SECRET}"),
            at: 1,
            prompt: format!("key {SECRET}"),
        },
        Observation::TitleChanged {
            session: "s1".into(),
            title: format!("title {SECRET}"),
        },
    ] {
        let json = serde_json::to_string(&observe(&o, &secrets())).unwrap();
        assert!(!json.contains(SECRET), "{json}");
        assert!(json.contains("***"), "{json}");
    }
}

/// T107-006: a turn's label and text, a chat's title: a secret with slashes in it is hidden, a
/// path is not.
#[test]
fn t107_006_labels_hide_secrets_with_slashes_and_show_paths() {
    let stored = |said: &str| {
        let title = Observation::TitleChanged {
            session: "s1".into(),
            title: said.into(),
        };
        let batches = [observe(&turn(said), &[]), observe(&title, &[])];
        serde_json::to_string(&batches).unwrap()
    };
    for secret in SECRETS {
        let json = stored(&format!("use {secret} now"));
        assert!(!json.contains(secret), "{json}");
        assert_eq!(json.matches("use *** now").count(), 4, "{json}");
    }
    for (url, password) in URLS {
        let json = stored(&format!("use {url} now"));
        for part in password.split(['/', '@', '?']).filter(|p| p.len() > 1) {
            assert!(!json.contains(part), "{part}: {json}");
        }
    }
    for path in PATHS {
        let json = stored(&format!("read {path} now"));
        assert!(!json.contains("***"), "{json}");
        assert_eq!(
            json.matches(&format!("read {path} now")).count(),
            4,
            "{json}"
        );
    }
}

/// T107-017: a turn's label and text and a chat's title: a secret in a link's path is `***`, a
/// link's query is dropped, an ordinary link stays.
#[test]
fn t107_017_labels_hide_a_secret_in_a_link() {
    let stored = |link: &str| {
        let said = format!("see {link} now");
        let title = Observation::TitleChanged {
            session: "s1".into(),
            title: said.clone(),
        };
        let batches = [observe(&turn(&said), &[]), observe(&title, &[])];
        serde_json::to_string(&batches).unwrap()
    };
    for (link, secret) in PATH_LINKS {
        let json = stored(link);
        assert!(!json.contains(secret), "{json}");
        let hidden = format!("see {} now", link.replacen(secret, "***", 1));
        assert!(json.contains(&hidden), "{hidden}: {json}");
    }
    for (link, secret) in QUERY_LINKS {
        let json = stored(link);
        assert!(!json.contains(secret), "{json}");
        let kept = link.split(['?', '#']).next().unwrap();
        assert!(json.contains(&format!("see {kept} now")), "{json}");
    }
    for link in PLAIN_LINKS {
        let json = stored(link);
        assert!(!json.contains("***"), "{json}");
    }
}

#[test]
fn texts_and_labels_are_capped() {
    let long = "word ".repeat(400);
    let b = observe(&turn(&long), &[]);
    let t = b.nodes.iter().find(|n| n.kind == NodeKind::Turn).unwrap();
    assert_eq!(t.label.chars().count(), 120);
    assert!(t.label.ends_with('…'));
    assert_eq!(t.text.chars().count(), 300);
    let s = b
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Session)
        .unwrap();
    assert_eq!(s.label.chars().count(), 100);

    let b = observe(
        &Observation::TurnFinished {
            session: "s1".into(),
            turn: 1,
            end: "completed".into(),
            answer: long.clone(),
            at: 1,
            prompt: long.clone(),
        },
        &[],
    );
    // prompt 300 + "\n\n" + answer 300
    assert_eq!(b.nodes[0].text.chars().count(), 602);

    let b = observe(&call_with(&[], &[], &[], Some("x".repeat(1000))), &[]);
    let c = b.nodes.iter().find(|n| n.kind == NodeKind::Call).unwrap();
    assert_eq!(c.text.chars().count(), 256);

    let b = observe(
        &Observation::Verdict {
            session: "s1".into(),
            turn: 1,
            class: "verified".into(),
            summary: long,
            at: 1,
        },
        &[],
    );
    assert_eq!(b.nodes[0].text.chars().count(), 300);
}

#[test]
fn refused_paths_make_no_file_node() {
    let b = observe(&call(), &[]);
    let files: Vec<&str> = b
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::File)
        .map(|n| n.key.as_str())
        .collect();
    assert_eq!(
        files,
        ["file:scripts/build.sh", "file:src/a.rs", "file:src/b.rs"]
    );
    let json = serde_json::to_string(&b.edges).unwrap();
    assert!(!json.contains("passwd") && !json.contains("target/debug"));
    let call = b.nodes.iter().find(|n| n.kind == NodeKind::Call).unwrap();
    assert_eq!(
        call.extra["refused"],
        serde_json::json!(["target/debug/x", "/etc/passwd"])
    );
    let Derive::About { paths, .. } = &b.derive[0] else {
        panic!("about");
    };
    assert!(!paths.iter().any(|p| p.contains("passwd")));
}

#[test]
fn a_call_with_paths_derives_about_and_one_without_does_not() {
    let b = observe(&call(), &[]);
    assert_eq!(
        b.derive,
        [Derive::About {
            session: "s1".into(),
            turn: 1,
            paths: vec![
                "scripts/build.sh".into(),
                "src/a.rs".into(),
                "src/b.rs".into()
            ],
        }]
    );
    let bare = call_with(&[], &[], &["/outside"], None);
    let b = observe(&bare, &[]);
    assert!(b.derive.is_empty());
    assert!(!b.nodes.iter().any(|n| n.kind == NodeKind::File));
}

#[test]
fn a_script_is_ran_as_a_file_and_a_program_as_a_dependency() {
    let b = observe(&call(), &[]);
    let ran: Vec<&str> = b
        .edges
        .iter()
        .filter(|e| e.relation == Relation::Ran)
        .map(|e| e.dst_key.as_str())
        .collect();
    assert_eq!(ran, ["dep:program:cargo", "file:scripts/build.sh"]);
}

#[test]
fn the_conversation_lands_in_a_store() {
    let store = MemStore::new();
    // The walk's view: a package with a module holding src/a.rs.
    let mut walk = Batch::default();
    for (key, kind, label, path) in [
        ("pkg:.", NodeKind::Package, "proj", None),
        ("mod:src", NodeKind::Module, "src", None),
        ("file:src/a.rs", NodeKind::File, "a.rs", Some("src/a.rs")),
    ] {
        walk.nodes.push(NewNode {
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
            extra: serde_json::json!({}),
            trust: Trust::Structural,
            author: None,
            packet: None,
        });
    }
    for (src, dst) in [("pkg:.", "mod:src"), ("mod:src", "file:src/a.rs")] {
        walk.edges.push(NewEdge {
            src_key: src.into(),
            dst_key: dst.into(),
            relation: Relation::Contains,
            origin: Origin::Det,
            source: "walk".into(),
            confidence: 1.0,
            evidence: Evidence::default(),
            valid_from: 1,
            trust: Trust::Structural,
            author: None,
            packet: None,
            extra: serde_json::json!({}),
        });
    }
    store.apply(walk, 1).unwrap();
    for o in [
        started(),
        turn("fix the parser bug"),
        call(),
        verdict(),
        finished(),
    ] {
        let applied = store.apply(observe(&o, &[]), 200).unwrap();
        assert_eq!(applied.rejected_items, 0, "{o:?}");
    }
    let turn = store.node("turn:s1/1").unwrap().unwrap();
    assert_eq!(turn.label, "fix the parser bug");
    assert!(turn.text.contains("off-by-one"));
    let ses = store.node("ses:s1").unwrap().unwrap();
    // `TurnStarted` 1 relabels the session with its first prompt (§2.1).
    assert_eq!(ses.label, "fix the parser bug");
    let about = |id| {
        store
            .edges_of(id)
            .unwrap()
            .into_iter()
            .filter(|e| e.relation == Relation::About && e.src == id)
            .map(|e| store.node_by_id(e.dst).unwrap().unwrap().key)
            .collect::<Vec<_>>()
    };
    assert_eq!(about(turn.id), ["mod:src"]);
    assert_eq!(about(ses.id), ["pkg:."]);
    assert_eq!(store.stats().unwrap().sessions, 1);
}

#[test]
fn a_title_relabels_the_session_and_an_empty_one_does_nothing() {
    let b = observe(
        &Observation::TitleChanged {
            session: "s1".into(),
            title: "  ".into(),
        },
        &[],
    );
    assert!(b.is_empty());
    let b = observe(
        &Observation::SessionStarted {
            session: "s9".into(),
            title: None,
            project_root: "/p".into(),
            at: 1,
        },
        &[],
    );
    let ses = b
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Session)
        .unwrap();
    assert_eq!(ses.label, "s9");
    // The project root is not stored (a home path is personal data).
    assert!(!serde_json::to_string(&b).unwrap().contains("\"/p\""));
}

#[test]
fn turn_finished_without_a_prompt_still_parses() {
    // `prompt` is `#[serde(default)]` (KC3 amendment): old JSON stays valid.
    let o: Observation = serde_json::from_value(serde_json::json!({
        "observation": "turn_finished", "session": "s", "turn": 2, "end": "completed",
        "answer": "done", "at": 5
    }))
    .unwrap();
    let b = observe(&o, &[]);
    assert_eq!(b.nodes[0].text, "done");
}

/// A-K7: a session's label is its first prompt (or title) cut at 100 characters on a word
/// boundary, never inside a word.
#[test]
fn a_session_label_is_cut_on_a_word_boundary() {
    let prompt = "Please look at the permission rules in the core crate and explain why the \
                  forced ask for knowledge files never offers always";
    let b = observe(
        &Observation::TurnStarted {
            session: "s1".into(),
            turn: 1,
            prompt: prompt.into(),
            at: 1,
        },
        &[],
    );
    let label = &b.nodes.iter().find(|n| n.key == "ses:s1").unwrap().label;
    assert!(label.chars().count() <= 100, "{label}");
    assert!(label.ends_with('…'), "{label}");
    let words = label.trim_end_matches('…');
    assert!(prompt.starts_with(words));
    assert_eq!(prompt[words.len()..].chars().next(), Some(' '), "{label}");
    assert_eq!(b.session.as_deref(), Some("s1"));
    // A single word longer than the cap is cut inside it.
    let long = "x".repeat(150);
    let b = observe(
        &Observation::TitleChanged {
            session: "s1".into(),
            title: long,
        },
        &[],
    );
    assert_eq!(b.nodes[0].label.chars().count(), 100);
}
