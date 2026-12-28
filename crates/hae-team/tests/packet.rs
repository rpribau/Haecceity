//! §12 row Packets (docs/design/KNOWLEDGE-CORE-2.md §5.3, §5.4; audit F5, F7, F8, F19): a project
//! store fixture → packet golden; a planted credential refused with the line; `team.redact`;
//! level `work` has no `text`; nothing outside the repository; a repository outside the scope
//! builds nothing.

use hae_knowledge::*;
use hae_team::packet::*;
use hae_team::{Scope, Vocabulary};
use serde_json::json;

/// 2025-12-18T10:00:00Z.
const NOW: u64 = 1_700_042_400;
const START: u64 = NOW - 3_000;
const DAY: u64 = 86_400;

fn node(key: &str, kind: NodeKind, label: &str, at: u64) -> NewNode {
    NewNode {
        key: key.into(),
        kind,
        label: label.into(),
        text: String::new(),
        origin: Origin::Det,
        source: "test".into(),
        confidence: 1.0,
        evidence: Evidence::default(),
        valid_from: at,
        extra: json!({}),
        trust: Trust::Structural,
        author: None,
        packet: None,
    }
}

fn edge(src: &str, dst: &str, relation: Relation) -> NewEdge {
    NewEdge {
        src_key: src.into(),
        dst_key: dst.into(),
        relation,
        origin: Origin::Det,
        source: "test".into(),
        confidence: 1.0,
        evidence: Evidence::default(),
        valid_from: START,
        trust: Trust::Structural,
        author: None,
        packet: None,
        extra: json!({}),
    }
}

/// One session on `repo:github.com/acme/billing`, branch `feat/42-export-timeout`: an edit, a
/// read of a doc, of a `.env` and of an absolute path; a topic, a decision with a span; a commit
/// inside the session and one before it; a structural link to a card titled `title`. The chat's
/// own title is made of the person's words ([`PROMPT`]). As a store with no change facts is.
const PROMPT: &str = "please fix the timeout my boss complained about";

fn project(title: &str) -> MemStore {
    let store = MemStore::new();
    let mut b = Batch::default();
    let mut n = |key: &str, kind, label: &str, at| {
        let x = node(key, kind, label, at);
        b.nodes.push(x);
    };
    n("ses:s1", NodeKind::Session, PROMPT, START);
    n("turn:s1/1", NodeKind::Turn, "fix it", START + 10);
    n("turn:s1/2", NodeKind::Turn, "check it", START + 600);
    n("call:s1/1/1", NodeKind::Call, "edit", START + 20);
    n("call:s1/2/1", NodeKind::Call, "read", START + 610);
    n("verdict:s1/2", NodeKind::Verdict, "checked", START + 900);
    for path in [
        "crates/billing/src/timeout.rs",
        "docs/exports.md",
        ".env.local",
        "/etc/passwd",
    ] {
        n(&format!("file:{path}"), NodeKind::File, path, START);
    }
    n(
        "repo:github.com/acme/billing",
        NodeKind::Repository,
        "acme/billing",
        START,
    );
    n(
        "branch:github.com/acme/billing@feat/42-export-timeout",
        NodeKind::Branch,
        "feat/42-export-timeout",
        START,
    );
    n(
        "topic:invoice-csv-export",
        NodeKind::Topic,
        "invoice csv export",
        START,
    );
    n(
        "decision:retry-three-times",
        NodeKind::Decision,
        "Retry three times before failing the export",
        START,
    );
    n(
        "span:crates/billing/src/timeout.rs:40-61",
        NodeKind::Span,
        "40-61",
        START,
    );
    n("history:.", NodeKind::History, "History", START);
    n(
        "commit:3f9c00000000000000000000000000000000abcd",
        NodeKind::Commit,
        "fix",
        START + 700,
    );
    n(
        "commit:1111000000000000000000000000000000000000",
        NodeKind::Commit,
        "older",
        START - 86_400,
    );
    n(
        "card:github.com/acme/billing#42",
        NodeKind::Card,
        title,
        START,
    );
    for x in b.nodes.iter_mut() {
        match x.key.as_str() {
            "call:s1/1/1" => x.extra = json!({"call_class": "change"}),
            "call:s1/2/1" => x.extra = json!({"call_class": "read"}),
            "verdict:s1/2" => x.extra = json!({"class": "checked"}),
            "branch:github.com/acme/billing@feat/42-export-timeout" => {
                x.extra =
                    json!({"base": "main", "head": "3f9c00000000000000000000000000000000abcd"})
            }
            "topic:invoice-csv-export" | "decision:retry-three-times" => {
                x.origin = Origin::Model;
                x.trust = Trust::Proposed;
                x.text = "The export retries with a timeout of 30 s.".into();
            }
            _ => {}
        }
    }
    let e = |b: &mut Batch, s: &str, d: &str, r| b.edges.push(edge(s, d, r));
    e(&mut b, "ses:s1", "turn:s1/1", Relation::Contains);
    e(&mut b, "ses:s1", "turn:s1/2", Relation::Contains);
    e(&mut b, "turn:s1/1", "call:s1/1/1", Relation::Contains);
    e(&mut b, "turn:s1/2", "call:s1/2/1", Relation::Contains);
    e(&mut b, "turn:s1/2", "verdict:s1/2", Relation::Contains);
    e(
        &mut b,
        "call:s1/1/1",
        "file:crates/billing/src/timeout.rs",
        Relation::Touches,
    );
    for path in [
        "crates/billing/src/timeout.rs",
        "docs/exports.md",
        ".env.local",
        "/etc/passwd",
    ] {
        e(
            &mut b,
            "call:s1/2/1",
            &format!("file:{path}"),
            Relation::Touches,
        );
    }
    e(
        &mut b,
        "ses:s1",
        "repo:github.com/acme/billing",
        Relation::WorksOn,
    );
    e(
        &mut b,
        "ses:s1",
        "branch:github.com/acme/billing@feat/42-export-timeout",
        Relation::WorksOn,
    );
    e(
        &mut b,
        "topic:invoice-csv-export",
        "ses:s1",
        Relation::Groups,
    );
    e(
        &mut b,
        "decision:retry-three-times",
        "turn:s1/1",
        Relation::Supports,
    );
    e(
        &mut b,
        "decision:retry-three-times",
        "span:crates/billing/src/timeout.rs:40-61",
        Relation::Supports,
    );
    e(
        &mut b,
        "history:.",
        "commit:3f9c00000000000000000000000000000000abcd",
        Relation::Contains,
    );
    e(
        &mut b,
        "history:.",
        "commit:1111000000000000000000000000000000000000",
        Relation::Contains,
    );
    let mut link = edge("ses:s1", "card:github.com/acme/billing#42", Relation::Links);
    link.extra = json!({"by": "branch"});
    b.edges.push(link);
    store.apply(b, NOW).unwrap();
    store
}

fn vocabulary() -> Vocabulary {
    serde_json::from_value(json!({
        "v": 1, "version": 3,
        "concepts": [{"slug": "invoice-export", "label": "Invoice export", "status": "active",
                      "aliases": ["invoice csv export"], "since": "2025-12-01"}]
    }))
    .unwrap()
}

fn input<'a>(
    scope: &'a Scope,
    vocab: &'a Vocabulary,
    redact: &'a [String],
    level: Level,
) -> PacketInput<'a> {
    PacketInput {
        session: "s1",
        team_hash: "0123456789abcdef",
        author: "acct:github.com/alice",
        key_fingerprint: "SHA256:alice",
        level,
        redact,
        redact_labels: &[],
        secrets: &[],
        vocabulary: Some(vocab),
        scope,
        ended: None,
        now: NOW,
    }
}

fn scope() -> Scope {
    Scope {
        organizations: vec!["github.com/acme".into()],
        repositories: vec![],
    }
}

fn redact() -> Vec<String> {
    hae_config::TeamConfig::default().redact
}

#[test]
fn a_project_store_makes_this_packet() {
    let store = project("Fix the invoice export timeout");
    let (scope, vocab, redact) = (scope(), vocabulary(), redact());
    let mut packet = build(&store, &input(&scope, &vocab, &redact, Level::Work)).unwrap();
    assert_eq!(
        uuid::Uuid::parse_str(&packet.id).unwrap().get_version_num(),
        7
    );
    assert_eq!(packet.built_at % 3_600, 0);
    packet.id = "<uuid v7>".into();
    insta::assert_snapshot!(view(&packet));
    // Never the session id, a start, an end, a turn count, a machine, a model.
    let text = view(&packet);
    for absent in [
        "\"s1\"",
        "started",
        "ended",
        "turns",
        "machine",
        "model",
        "/etc/passwd",
        ".env",
        "boss",
    ] {
        assert!(!text.contains(absent), "{absent}");
    }
    assert!(packet.notes.iter().all(|n| n.text.is_none()));
}

#[test]
fn level_notes_carries_the_note_texts() {
    let store = project("Fix the invoice export timeout");
    let (scope, vocab, redact) = (scope(), vocabulary(), redact());
    let packet = build(&store, &input(&scope, &vocab, &redact, Level::Notes)).unwrap();
    assert_eq!(
        packet.notes[1].text.as_deref(),
        Some("The export retries with a timeout of 30 s.")
    );
}

#[test]
fn a_planted_credential_refuses_the_packet() {
    let store = project("set OPENAI_API_KEY in the export job");
    let (scope, vocab, redact) = (scope(), vocabulary(), redact());
    let refusal = build(&store, &input(&scope, &vocab, &redact, Level::Work)).unwrap_err();
    assert_eq!(
        refusal.to_string(),
        "refused: credential named: OPENAI_API_KEY"
    );
    let store = project("see https://internal.acme.example/runbook");
    let refusal = build(&store, &input(&scope, &vocab, &redact, Level::Work)).unwrap_err();
    assert!(
        refusal.to_string().starts_with("refused: network endpoint"),
        "{refusal}"
    );
    // A known secret value is scrubbed before the scanner looks.
    let store = project("token hunter2 rotated");
    let secrets = vec!["hunter2".to_owned()];
    let mut i = input(&scope, &vocab, &redact, Level::Work);
    i.secrets = &secrets;
    assert_eq!(
        build(&store, &i).unwrap().session.title,
        "token *** rotated"
    );
}

#[test]
fn redaction_globs_and_label_regexes() {
    let store = project("Fix the ACME-1234 export");
    let (scope, vocab) = (scope(), vocabulary());
    let redact = vec!["docs/**".to_owned()];
    let labels = vec!["ACME-[0-9]+".to_owned()];
    let mut i = input(&scope, &vocab, &redact, Level::Work);
    i.redact_labels = &labels;
    let packet = build(&store, &i).unwrap();
    let paths: Vec<&str> = packet.touched.iter().map(|t| t.path.as_str()).collect();
    // `docs/**` gone; `.env.local` stays without the default globs (the person replaced them),
    // and an absolute path never leaves.
    assert_eq!(paths, [".env.local", "crates/billing/src/timeout.rs"]);
    assert_eq!(packet.session.title, "Fix the export");
}

#[test]
fn outside_the_scope_nothing_is_built() {
    let store = project("x");
    let (vocab, redact) = (vocabulary(), redact());
    let other = Scope {
        organizations: vec!["github.com/other".into()],
        repositories: vec![],
    };
    let refusal = build(&store, &input(&other, &vocab, &redact, Level::Work)).unwrap_err();
    assert_eq!(refusal, Refusal::OutOfScope);
    // The exact repository in scope works too.
    let exact = Scope {
        organizations: vec![],
        repositories: vec!["repo:github.com/acme/billing".into()],
    };
    assert!(build(&store, &input(&exact, &vocab, &redact, Level::Work)).is_ok());
    // An unknown session: nothing to publish.
    let mut i = input(&exact, &vocab, &redact, Level::Work);
    i.session = "nope";
    assert_eq!(build(&store, &i).unwrap_err(), Refusal::Empty);
}

#[test]
fn concepts_follow_the_vocabulary() {
    let store = project("x");
    let (scope, redact) = (scope(), redact());
    let mut vocab = vocabulary();
    // Renamed since: the alias still resolves; retired and merged: the replacement.
    vocab.concepts[0].status = hae_team::ConceptStatus::Retired;
    vocab.concepts[0].replaced_by = Some("exports".into());
    vocab.concepts.push(
        serde_json::from_value(json!({
            "slug": "exports", "label": "Exports", "status": "active", "since": "2025-12-10"
        }))
        .unwrap(),
    );
    let packet = build(&store, &input(&scope, &vocab, &redact, Level::Work)).unwrap();
    assert_eq!(packet.concepts, ["exports"]);
}

/// An edge that states a change (CH2).
fn change(call: &str, path: &str, kind: &str) -> NewEdge {
    let mut e = edge(call, &format!("file:{path}"), Relation::Touches);
    e.evidence.path = Some(path.into());
    e.extra = json!({ CHANGE_KEY: kind });
    e
}

/// T98-004: with what each call changed in the store, the record says `created`, `edited` and
/// `read` as they were, the symbols the session's hunks were in (not every one the build read
/// again), and the commits it made or that carry its work, whenever they were made.
#[test]
fn the_record_states_what_the_session_did() {
    let store = project("Fix the invoice export timeout");
    let (path, made_file) = (
        "crates/billing/src/timeout.rs",
        "crates/billing/src/retry.rs",
    );
    let mut b = Batch::default();
    b.nodes.push(node(
        &format!("file:{made_file}"),
        NodeKind::File,
        "retry.rs",
        START,
    ));
    b.nodes
        .push(node("call:s1/2/2", NodeKind::Call, "write", START + 620));
    b.edges
        .push(edge("turn:s1/2", "call:s1/2/2", Relation::Contains));
    b.edges.push(change("call:s1/1/1", path, "edited"));
    b.edges.push(change("call:s1/2/2", made_file, "created"));
    b.edges.push(change("call:s1/1/1", made_file, "edited"));
    // Every symbol of the file is read again by the build; the hunks were in two of them.
    for (qual, touched) in [
        ("Timeout::new", true),
        ("retry_after", true),
        ("retry_after#2", true),
        ("untouched", false),
    ] {
        let key = format!("sym:{path}::{qual}");
        b.nodes.push(node(&key, NodeKind::Symbol, qual, START));
        (b.edges).push(edge(&format!("file:{path}"), &key, Relation::Defines));
        if touched {
            b.edges.push(edge("turn:s1/1", &key, Relation::Touches));
        }
    }
    let (after, guess) = ("a".repeat(40), "b".repeat(40));
    for (sha, trust) in [(&after, Trust::Structural), (&guess, Trust::Proposed)] {
        let key = format!("commit:{sha}");
        b.nodes
            .push(node(&key, NodeKind::Commit, "later", NOW + DAY));
        let mut e = edge("ses:s1", &key, Relation::Produced);
        e.trust = trust;
        b.edges.push(e);
    }
    store.apply(b, NOW).unwrap();

    let (scope, vocab, redact) = (scope(), vocabulary(), redact());
    let packet = build(&store, &input(&scope, &vocab, &redact, Level::Work)).unwrap();
    let touched: Vec<(&str, Change, Vec<&str>)> = (packet.touched.iter())
        .map(|t| {
            let symbols = t.symbols.iter().map(String::as_str).collect();
            (t.path.as_str(), t.change, symbols)
        })
        .collect();
    assert_eq!(
        touched,
        [
            (made_file, Change::Created, vec![]),
            (path, Change::Edited, vec!["Timeout::new", "retry_after"]),
            ("docs/exports.md", Change::Read, vec![]),
        ]
    );
    // Not the commit of that hour no chat of this machine made.
    assert_eq!(packet.commits, [after]);

    // T107-009: past the cap of a file, the record says how many it does not name
    let mut b = Batch::default();
    for n in 0..25 {
        let key = format!("sym:{path}::helper_{n:02}");
        b.nodes.push(node(
            &key,
            NodeKind::Symbol,
            &format!("helper_{n:02}"),
            START,
        ));
        b.edges.push(edge("turn:s1/1", &key, Relation::Touches));
    }
    store.apply(b, NOW).unwrap();
    let packet = build(&store, &input(&scope, &vocab, &redact, Level::Work)).unwrap();
    let file = packet.touched.iter().find(|t| t.path == path).unwrap();
    assert_eq!((file.symbols.len(), file.more_symbols), (20, 7));
    assert!(hae_team::packet::view(&packet).contains("\"more_symbols\": 7"));

    // a symbol shaped like a credential refuses the packet, as any string does
    let mut b = Batch::default();
    let key = format!("sym:{path}::GITHUB_TOKEN");
    b.nodes
        .push(node(&key, NodeKind::Symbol, "GITHUB_TOKEN", START));
    b.edges.push(edge("turn:s1/1", &key, Relation::Touches));
    store.apply(b, NOW).unwrap();
    let refusal = build(&store, &input(&scope, &vocab, &redact, Level::Work)).unwrap_err();
    assert!(refusal.to_string().contains("GITHUB_TOKEN"), "{refusal}");
}

/// T102-004: the record of a chat whose files left the folder (another branch checked out, then a
/// build) is the record it had.
#[test]
fn a_file_that_leaves_the_folder_stays_in_the_record() {
    let store = project("Fix the invoice export timeout");
    let path = "crates/billing/src/timeout.rs";
    let mut b = Batch::default();
    let mut file = node(&format!("file:{path}"), NodeKind::File, "timeout.rs", START);
    file.evidence.path = Some(path.into());
    b.nodes.push(file);
    let mut touch = change("call:s1/1/1", path, "edited");
    touch.source = "engine".into();
    touch.evidence.session = Some("s1".into());
    b.edges.push(touch);
    store.apply(b, NOW).unwrap();
    let (scope, vocab, redact) = (scope(), vocabulary(), redact());
    let record = || {
        let packet = build(&store, &input(&scope, &vocab, &redact, Level::Work)).unwrap();
        (packet.touched.into_iter())
            .map(|t| (t.path, t.change))
            .collect::<Vec<_>>()
    };
    let before = record();
    assert!(before.contains(&(path.to_owned(), Change::Edited)));
    let gone = Batch {
        gone_files: vec![path.into()],
        ..Batch::default()
    };
    store.apply(gone, NOW + 1).unwrap();
    assert_eq!(record(), before);
}

/// T98-005: the record's title is the linked card's, never the chat's, which is made of the
/// person's prompt; the card the person confirmed goes before the branch's, a proposed one or
/// one known only by its number gives none; and the mark the engine writes for a path outside the
/// project is no path.
#[test]
fn a_prompt_and_an_outside_path_never_leave() {
    let (scope, vocab, redact) = (scope(), vocabulary(), redact());
    let i = input(&scope, &vocab, &redact, Level::Work);
    let number = "card:github.com/acme/billing#42";
    let store = project(number);
    assert_eq!(build(&store, &i).unwrap().session.title, "");
    let link = |label: &str, trust| {
        let key = format!("card:{label}");
        let mut b = Batch::default();
        b.nodes.push(node(&key, NodeKind::Card, label, START));
        let mut e = edge("ses:s1", &key, Relation::Links);
        e.trust = trust;
        b.edges.push(e);
        b.nodes
            .push(node("file:<outside>", NodeKind::File, "<outside>", START));
        (b.edges).push(edge("call:s1/2/1", "file:<outside>", Relation::Touches));
        store.apply(b, NOW).unwrap();
        build(&store, &i).unwrap()
    };
    assert_eq!(link("Maybe this", Trust::Proposed).session.title, "");
    let packet = link("Retry exports", Trust::Confirmed);
    assert_eq!(packet.session.title, "Retry exports");
    let text = view(&packet);
    assert!(
        !text.contains("boss") && !text.contains("outside"),
        "{text}"
    );
}

/// TK6 measurement (not a check): one packet's build from the fixture project store.
/// `cargo test --release -p hae-team --test packet -- --ignored --nocapture`
#[test]
#[ignore = "a measurement"]
fn measure_build() {
    let store = project("Fix the invoice export timeout");
    let (scope, vocab, redact) = (scope(), vocabulary(), redact());
    let i = input(&scope, &vocab, &redact, Level::Work);
    let t = std::time::Instant::now();
    for _ in 0..1_000 {
        build(&store, &i).unwrap();
    }
    println!("packet build: {:.3} ms each", t.elapsed().as_secs_f64());
}
