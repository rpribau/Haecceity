//! TK0's contract (docs/design/KNOWLEDGE-CORE-2.md §5.3, §3.5, §5.2, §8.2, §8.3, §10): the JSON
//! of every team file and of the four `--json` views, the caps, and the `ssh-key` operations the
//! signing code is built from. FROZEN for the wave: TK5 copies the view JSON below into its
//! vitest fixtures (as KC5 did with `hae-knowledge/tests/contract.rs`).

use hae_knowledge::Trust;
use hae_team::*;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

fn round_trip<T>(value: Value) -> T
where
    T: serde::de::DeserializeOwned + serde::Serialize,
{
    let parsed: T = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(serde_json::to_value(&parsed).unwrap(), value);
    parsed
}

/// §5.3's packet, field for field (audit F7: no `machine`, `started`, `ended`, `turns`).
#[test]
fn packet_json() {
    let value = json!({
        "v": 1,
        "id": "019b2c4e-5a00-7000-8000-00000000002a",
        "author": "acct:github.com/alice",
        "key": "SHA256:Xm2Qn0o4rC8Q1jv0oQm6bq1Hq0gNnJcGqfPq9l0h9mU",
        "level": "work",
        "built_at": 1700049600,
        "session": {
            "ref": "s:9f2a0b1c2d3e4f50",
            "title": "Fix the invoice export timeout",
            "day": "2026-12-18",
            "verdict": "checked"
        },
        "repository": {"key": "repo:github.com/acme/billing", "branch": "feat/42-export-timeout",
                       "base": "main", "head": "3f9c"},
        "touched": [
            {"path": "crates/billing/src/timeout.rs", "change": "edited",
             "symbols": ["retry_after", "Timeout::new"]},
            {"path": "docs/exports.md", "change": "read", "symbols": []}
        ],
        "commits": ["3f9c", "77ab"],
        "cards": [{"key": "card:github.com/acme/billing#42", "trust": "structural", "by": "branch"}],
        "concepts": ["invoice-export"],
        "notes": [
            {"kind": "topic", "label": "invoice csv export", "trust": "proposed", "text": null,
             "evidence": []},
            {"kind": "decision", "label": "Retry three times before failing the export",
             "trust": "proposed", "text": null,
             "evidence": [{"path": "crates/billing/src/timeout.rs", "start": 40, "end": 61}]}
        ]
    });
    use hae_team::packet::*;
    let p: Packet = round_trip(value);
    assert_eq!(p.level, Level::Work);
    assert_eq!(
        p.session,
        PacketSession {
            reference: "s:9f2a0b1c2d3e4f50".into(),
            title: "Fix the invoice export timeout".into(),
            day: "2026-12-18".into(),
            verdict: Some("checked".into()),
        }
    );
    assert_eq!(
        p.repository,
        PacketRepository {
            key: "repo:github.com/acme/billing".into(),
            branch: Some("feat/42-export-timeout".into()),
            base: Some("main".into()),
            head: Some("3f9c".into()),
        }
    );
    assert_eq!(
        p.touched[0],
        Touched {
            path: "crates/billing/src/timeout.rs".into(),
            change: Change::Edited,
            symbols: vec!["retry_after".into(), "Timeout::new".into()],
            more_symbols: 0,
        }
    );
    assert_eq!(
        p.cards,
        [PacketCard {
            key: "card:github.com/acme/billing#42".into(),
            trust: Trust::Structural,
            by: "branch".into(),
        }]
    );
    assert_eq!(
        p.notes[1],
        Note {
            kind: "decision".into(),
            label: "Retry three times before failing the export".into(),
            trust: Trust::Proposed,
            text: None,
            evidence: vec![NoteEvidence {
                path: "crates/billing/src/timeout.rs".into(),
                start: Some(40),
                end: Some(61),
            }],
        }
    );
    // The caps are the design's.
    assert_eq!(
        (PACKET_MAX_BYTES, TOUCHED_MAX, COMMITS_MAX, NOTES_MAX),
        (65_536, 200, 50, 30)
    );
    assert_eq!(
        (TITLE_MAX, NOTE_TEXT_MAX, BUILT_AT_GRANULARITY),
        (100, 300, 3_600)
    );
    assert_eq!(
        session_ref("0123456789abcdef", "ses_1"),
        session_ref("0123456789abcdef", "ses_1")
    );
    assert_ne!(
        session_ref("0123456789abcdef", "ses_1"),
        session_ref("fedcba9876543210", "ses_1")
    );
    assert!(session_ref("0123456789abcdef", "ses_1").starts_with("s:"));
    assert_eq!(session_ref("0123456789abcdef", "ses_1").len(), 18);
    assert_eq!(
        packet_path("alice", 1700049600, "019b"),
        "people/alice/packets/2023/11/019b.json"
    );
}

#[test]
fn identity_and_roster_json() {
    let identity = json!({
        "v": 1, "login": "alice", "primary": "acct:github.com/alice",
        "accounts": ["acct:gitlab.com/alice-w"], "display": "Alice",
        "keys": [
            {"fingerprint": "SHA256:old", "public": "ssh-ed25519 AAAAold", "since": 1699990400,
             "until": 1700040400},
            {"fingerprint": "SHA256:new", "public": "ssh-ed25519 AAAAnew", "since": 1700040400}
        ],
        "email_hashes": ["5f2b"]
    });
    let id: Identity = round_trip(identity);
    assert!(id.keys[0].valid_at(1699990400) && !id.keys[0].valid_at(1700040400));
    assert!(id.keys[1].valid_at(1700040400) && id.keys[1].valid_at(u64::MAX));
    assert!(!id.keys[1].valid_at(1700040399));
    assert_eq!(id.keys[1].key8().len(), 8);
    assert_eq!(
        hae_team::cards::cards_file("0a1b2c3d"),
        "cards.0a1b2c3d.jsonl"
    );

    let roster = json!({
        "v": 1, "version": 3, "name": "billing", "organization": "org:github.com/acme",
        "scope": {"organizations": ["github.com/acme"], "repositories": ["repo:github.com/other/tool"]},
        "leads": [{"account": "acct:github.com/lead", "status": "active", "since": 1699990400,
                   "keys": [{"fingerprint": "SHA256:lead", "public": "ssh-ed25519 AAAAlead",
                             "since": 1699990400}]}],
        "members": [
            {"account": "acct:github.com/alice", "status": "active", "since": 1699990400,
             "keys": [{"fingerprint": "SHA256:new", "since": 1700040400}]},
            {"account": "acct:github.com/bob", "status": "left", "since": 1700090400, "keys": []}
        ],
        "policy": {"future_setting": true}
    });
    let r: Roster = round_trip(roster);
    assert_eq!(r.members[1].status, MemberStatus::Left);
    assert!(r.scope.contains("repo:github.com/acme/billing"));
    // A roster without the optional parts reads with their defaults.
    let minimal: Roster = serde_json::from_value(json!({
        "v": 1, "version": 1, "name": "t", "scope": {}, "leads": [], "members": []
    }))
    .unwrap();
    assert_eq!(minimal.organization, None);
    assert!(minimal.policy.is_empty());
}

/// §8.2: unknown fields survive a reader on an older version.
#[test]
fn vocabulary_json_keeps_unknown_fields() {
    let value = json!({
        "v": 1, "version": 7,
        "concepts": [
            {"slug": "invoice-export", "label": "Invoice export", "definition": "How invoices leave",
             "status": "active", "locked": true, "aliases": ["invoice csv", "export job"],
             "since": "2026-12-18", "author": "acct:github.com/lead", "colour": "blue"},
            {"slug": "errors", "label": "Error handling", "status": "retired", "locked": false,
             "aliases": [], "since": "2026-12-01", "replaced_by": "error-model"}
        ],
        "added_in_v2": {"x": 1}
    });
    let v: Vocabulary = round_trip(value);
    assert_eq!(v.concepts[1].status, ConceptStatus::Retired);
    assert_eq!(v.concepts[0].other["colour"], "blue");
    let proposal = json!({"v": 1, "id": "019b", "label": "Payments", "author": "acct:github.com/alice",
                          "created": "2026-12-18T10:00:00Z", "topic": "topic:payments"});
    round_trip::<ConceptProposal>(proposal);
    use hae_team::vocabulary::*;
    assert_eq!((LABEL_MAX, DEFINITION_MAX), (60, 300));
}

/// T107-004: a merge leaves the merged word as another name; a lead takes it off, and it is then
/// no name of the concept.
#[test]
fn t107_004_another_name_is_taken_off_a_concept() {
    use hae_team::vocabulary::OntologyVerb;
    let mut v: Vocabulary = serde_json::from_value(json!({
        "v": 1, "version": 1,
        "concepts": [
            {"slug": "price", "label": "Price", "status": "active", "locked": false,
             "aliases": [], "since": "2026-12-01"},
            {"slug": "order", "label": "Order", "status": "active", "locked": false,
             "aliases": ["Hold"], "since": "2026-12-01"}
        ]
    }))
    .unwrap();
    let lead = "acct:git.lab/lead";
    let merge = OntologyVerb::Merge {
        from: "order".into(),
        into: "price".into(),
    };
    v.apply(&merge, lead, "2026-12-02").unwrap();
    assert!(
        v.concept("price")
            .unwrap()
            .aliases
            .contains(&"Order".into())
    );
    let off = |alias: &str| OntologyVerb::Unalias {
        slug: "price".into(),
        alias: alias.into(),
    };
    v.apply(&off("order"), lead, "2026-12-02").unwrap();
    assert!(
        !v.concept("price")
            .unwrap()
            .aliases
            .contains(&"Order".into())
    );
    let err = v
        .apply(&off("order"), lead, "2026-12-02")
        .unwrap_err()
        .to_string();
    assert!(err.contains("has no other name"), "{err}");
}

/// §8.3's frontmatter (as JSON; the file is YAML-like frontmatter and a body).
#[test]
fn directive_json_and_caps() {
    let front = json!({
        "id": "019b2c4e-5a00-7000-8000-000000000001",
        "title": "Use the shared error type for every new crate",
        "author": "acct:github.com/lead",
        "created": "2026-12-18T10:00:00Z",
        "valid_from": "2026-12-18",
        "applies_to": ["repo:github.com/acme/billing", "concept:error-model"],
        "priority": "important",
        "supersedes": "019b2c4e-0000-7000-8000-000000000000"
    });
    let f: DirectiveFront = round_trip(front);
    assert_eq!(f.priority, Priority::Important);
    let minimal: DirectiveFront = serde_json::from_value(json!({
        "id": "1", "title": "t", "author": "acct:github.com/lead", "created": "2026-12-18T10:00:00Z",
        "valid_from": "2026-12-18", "applies_to": ["team"]
    }))
    .unwrap();
    assert_eq!(
        (minimal.priority, minimal.valid_to),
        (Priority::Normal, None)
    );
    assert!(Priority::Important > Priority::Normal);
    use hae_team::directive::*;
    assert_eq!((TITLE_MAX, BODY_MAX, LIVE_MAX), (80, 1_200, 20));
}

#[test]
fn card_lines_withdrawals_and_team_cards() {
    round_trip::<CardLine>(json!({
        "v": 1, "at": 1700049600, "kind": "link", "card": "card:github.com/acme/billing#42",
        "session": "s:9f2a0b1c2d3e4f50", "by": "acct:github.com/alice"
    }));
    round_trip::<CardLine>(json!({
        "v": 1, "at": 1700049600, "kind": "link", "card": "card:github.com/acme/billing#42",
        "branch": "github.com/acme/billing@feat/42-export-timeout", "by": "acct:github.com/lead"
    }));
    let pin: CardLine = round_trip(json!({
        "v": 1, "at": 1700049600, "kind": "pin", "card": "card:github.com/acme/billing#42",
        "lane": "next", "by": "acct:github.com/lead"
    }));
    assert_eq!(pin.kind, CardLineKind::Pin);
    round_trip::<CardLine>(json!({
        "v": 1, "at": 1, "kind": "no_card", "card": "", "session": "s:1", "by": "acct:h/l"
    }));
    round_trip::<Withdrawn>(json!({"v": 1, "packet": "019b", "at": 1700049600}));
    round_trip::<CardFile>(json!({
        "v": 1, "id": "019b", "title": "Rotate the signing keys", "body": "Every quarter.",
        "author": "acct:github.com/lead", "created": "2026-12-18T10:00:00Z", "state": "open",
        "repository": "repo:github.com/acme/billing", "labels": ["ops"], "assignees": ["alice"]
    }));
}

/// The `--json` of `/team` (status). TK5 draws exactly this.
#[test]
fn team_status_json() {
    let value = json!({
        "team": {"key": "team:0123456789abcdef", "name": "billing",
                 "repository": "https://github.com/acme/team-knowledge",
                 "organization": "org:github.com/acme", "roster_version": 3,
                 "vocabulary_version": 7},
        "role": "lead",
        "account": "acct:github.com/alice",
        "publish": "ask",
        "level": "work",
        "last_sync": 1700049600,
        "syncing": false,
        "offline": false,
        "packets_published": 12,
        "pending_publish": [{"session": "ses_01", "title": "Fix the invoice export timeout",
                             "files": 3, "commits": 2, "card": "card:github.com/acme/billing#42"}],
        "outbox": 1,
        "withheld": [{"login": "mallory", "file": "people/mallory/packets/2026/12/019b.json",
                      "reason": "unverified"}],
        "directives": [{"key": "directive:019b2c4e-5a00-7000-8000-000000000001",
                        "title": "Use the shared error type for every new crate",
                        "priority": "important", "author": "acct:github.com/lead",
                        "valid_from": "2026-12-18", "valid_to": null, "state": "new",
                        "applies": true}],
        "unplanned": [{"repository": "repo:github.com/acme/billing", "sessions": 3}],
        "evaluation": {"top1": 0.625, "top3": 0.875, "links": 40, "at": 1700049600,
                       "dropped": false}
    });
    let s: TeamStatus = round_trip(value);
    assert_eq!(s.role, Role::Lead);
    assert_eq!(s.directives[0].state, DirectiveState::New);
    // No team: every list empty, nothing else.
    round_trip::<TeamStatus>(json!({
        "team": null, "role": "none", "account": null, "publish": "ask", "level": "work",
        "last_sync": null, "syncing": false, "offline": false, "packets_published": 0,
        "pending_publish": [], "outbox": 0, "withheld": [], "directives": [], "unplanned": [],
        "evaluation": null
    }));
    for (state, name) in [
        (DirectiveState::Live, "live"),
        (DirectiveState::Muted, "muted"),
        (DirectiveState::Expired, "expired"),
        (DirectiveState::Replaced, "replaced"),
        (DirectiveState::Held, "held"),
    ] {
        assert_eq!(serde_json::to_value(state).unwrap(), json!(name));
    }
    for (role, name) in [(Role::Member, "member"), (Role::Reader, "reader")] {
        assert_eq!(serde_json::to_value(role).unwrap(), json!(name));
    }
}

/// The `--json` of `/kanban [repo]`.
#[test]
fn board_json() {
    let card = json!({
        "key": "card:github.com/acme/billing#42", "title": "Invoice export timeout",
        "repository": "repo:github.com/acme/billing", "number": 42, "is_pull": false,
        "url": "https://github.com/acme/billing/issues/42", "state": "open", "lane": "review",
        "status_by": "inferred:pr", "since": 1699990400, "stalled": false, "pinned_open": false,
        "assignees": ["alice"], "labels": ["bug"], "iteration": "Sprint 12", "sessions": 3,
        "maybe": 2, "pull_requests": [88],
        "history": [{"lane": "review", "cause": "PR #88 opened by bob", "at": 1699990400},
                    {"lane": "doing", "cause": "branch feat/42-export-timeout", "at": 1699890400}]
    });
    let value = json!({
        "repository": "repo:github.com/acme/billing",
        "cached_age": 120,
        "lanes": [
            {"lane": "backlog", "cards": []},
            {"lane": "next", "cards": []},
            {"lane": "doing", "cards": []},
            {"lane": "review", "cards": [card]},
            {"lane": "done", "cards": []}
        ],
        "unplanned": [{"repository": "repo:github.com/acme/billing",
                       "sessions": [{"key": "ses:s:9f2a0b1c2d3e4f50", "title": "Try the new parser",
                                     "day": "2026-12-18", "author": "acct:github.com/alice",
                                     "branch": "spike/parser"}]}]
    });
    let b: Board = round_trip(value);
    let lanes: Vec<Lane> = b.lanes.iter().map(|l| l.lane).collect();
    assert_eq!(lanes, Lane::ALL);
    for lane in Lane::ALL {
        assert_eq!(serde_json::to_value(lane).unwrap(), json!(lane.as_str()));
        assert_eq!(Lane::parse(lane.as_str()), Some(lane));
    }
}

/// The `--json` of `/team triage` and `/ontology`.
#[test]
fn triage_and_ontology_json() {
    let triage = json!({
        "scope": "team",
        "groups": [{
            "repository": "repo:github.com/acme/billing",
            "branch": "fix-export",
            "sessions": [{"key": "ses:s:9f2a0b1c2d3e4f50", "title": "Export retries",
                          "day": "2026-12-18", "author": "acct:github.com/alice", "branch": "fix-export"}],
            "proposals": [{"card": "card:github.com/acme/billing#42", "title": "Invoice export timeout",
                           "share": 0.75, "score": 2.5,
                           "reasons": ["same folder crates/billing/src", "title matches export"]}]
        }],
        "topics": [{"label": "invoice csv export", "sessions": 4}],
        "concept_proposals": [{"v": 1, "id": "019b", "label": "Payments",
                               "author": "acct:github.com/alice", "created": "2026-12-18T10:00:00Z"}],
        "evaluation": null
    });
    round_trip::<Triage>(triage);
    let ontology = json!({
        "version": 7,
        "lead": true,
        "concepts": [{"slug": "invoice-export", "label": "Invoice export",
                      "definition": "How invoices leave", "status": "active", "locked": true,
                      "aliases": ["invoice csv"], "since": "2026-12-18",
                      "author": "acct:github.com/lead", "sessions": 9}],
        "proposals": []
    });
    let o: OntologyView = round_trip(ontology);
    assert_eq!(o.concepts[0].concept.slug, "invoice-export");
    assert_eq!(o.concepts[0].sessions, 9);
}

/// The `ssh-key` 0.6 features TK0 declared (`ed25519`, `std`) are enough for everything §3.5
/// asks: a key from a 32-byte seed, OpenSSH encoding both halves, `sshsig` in a namespace,
/// verification refusing another key, another namespace and a changed byte, the fingerprint.
#[test]
fn ssh_key_covers_the_signing_rules() {
    use ssh_key::private::{Ed25519Keypair, KeypairData};
    use ssh_key::{HashAlg, LineEnding, PrivateKey, PublicKey, SshSig};
    let key = |seed: u8| {
        PrivateKey::new(
            KeypairData::Ed25519(Ed25519Keypair::from_seed(&[seed; 32])),
            "hae publishing key",
        )
        .unwrap()
    };
    let (alice, mallory) = (key(1), key(2));
    let bytes = br#"{"v":1,"id":"019b"}"#;
    let sig = alice
        .sign(sign::NAMESPACE, sign::HASH, bytes)
        .unwrap()
        .to_pem(LineEnding::LF)
        .unwrap();
    assert!(sig.starts_with("-----BEGIN SSH SIGNATURE-----"));
    let parsed = SshSig::from_pem(&sig).unwrap();
    let public = PublicKey::from_openssh(&alice.public_key().to_openssh().unwrap()).unwrap();
    public.verify(sign::NAMESPACE, bytes, &parsed).unwrap();
    assert!(public.verify("git", bytes, &parsed).is_err());
    assert!(
        public
            .verify(sign::NAMESPACE, br#"{"v":1,"id":"019c"}"#, &parsed)
            .is_err()
    );
    assert!(
        mallory
            .public_key()
            .verify(sign::NAMESPACE, bytes, &parsed)
            .is_err()
    );
    let fp = sign::fingerprint(&public);
    assert!(fp.starts_with("SHA256:"), "{fp}");
    assert_eq!(fp, public.fingerprint(HashAlg::Sha256).to_string());
    // The private half round-trips through the OpenSSH file format (`publish.key`).
    let pem = alice.to_openssh(LineEnding::LF).unwrap();
    assert_eq!(
        PrivateKey::from_openssh(pem.as_bytes())
            .unwrap()
            .public_key(),
        alice.public_key()
    );
}

/// UUID v7 ids from the locked `uuid` (audit F18): time-ordered.
#[test]
fn ids_are_uuid_v7() {
    let a = uuid::Uuid::now_v7();
    let b = uuid::Uuid::now_v7();
    assert_eq!(a.get_version_num(), 7);
    assert!(a < b);
    assert!(a.to_string().len() == 36);
}

/// CHATS-IN-ONTOLOGY.md §7.3, §8.3 (CH1): a card with and without `from_session` (a 0.3.0
/// card's bytes parse and are written back unchanged), a piece field for field, and the two new
/// verbs, whose arms later packages write, answering "not in this build" before anything is
/// read or signed.
#[test]
fn chat_pieces_and_cards_from_a_chat() {
    let old = r#"{"v":1,"id":"019b","title":"Rotate the signing keys","body":"Every quarter.","author":"acct:github.com/lead","created":"2026-12-18T10:00:00Z","state":"open","labels":[],"assignees":[]}"#;
    let card: CardFile = serde_json::from_str(old).unwrap();
    assert_eq!(card.from_session, None);
    assert_eq!(
        serde_json::to_string(&card).unwrap(),
        old,
        "a 0.3.0 card's bytes"
    );
    let from: CardFile = round_trip(json!({
        "v": 1, "id": "019c", "title": "Retry the export", "body": "",
        "author": "acct:gitea.example.org/alice", "created": "2026-12-20T10:00:00Z",
        "state": "open", "labels": [], "assignees": [], "from_session": "s:9f2a0b1c2d3e4f50"
    }));
    assert_eq!(from.from_session.as_deref(), Some("s:9f2a0b1c2d3e4f50"));

    let piece: ChatPiece = round_trip(json!({
        "v": 1, "id": "019b3c4e-0000-7000-8000-000000000001",
        "author": "acct:gitea.example.org/alice", "key": "SHA256:abc",
        "kind": "note", "built_at": 1699999200,
        "session": {"ref": "s:9f2a0b1c2d3e4f50", "title": "Fix the invoice export timeout", "day": "2026-12-20"},
        "text": "Retry three times with a doubling wait before failing the export",
        "said_by": "person",
        "about": [{"path": "crates/billing/src/timeout.rs", "start": 40, "end": 61}],
        "repository": "repo:gitea.example.org/acme/billing", "card": "card:x#42"
    }));
    assert_eq!(piece.kind, chat::PieceKind::Note);
    // A chat whose record was never published: no reference, an empty title, nothing about.
    let bare: ChatPiece = round_trip(json!({
        "v": 1, "id": "019b", "author": "acct:h/alice", "key": "SHA256:abc", "kind": "excerpt",
        "built_at": 1699999200, "session": {"title": "", "day": "2026-12-20"},
        "text": "…three times…", "said_by": "both", "about": [],
        "repository": "repo:h/acme/billing", "card": null
    }));
    assert_eq!(bare.session.ref_, None);
    assert_eq!(bare.said_by, chat::SaidBy::Both);
    // The piece holds no session id, no turn, no time finer than the hour.
    let bytes = serde_json::to_string(&piece).unwrap();
    for absent in [
        "\"turn\"",
        "\"session_id\"",
        "\"model\"",
        "\"provider\"",
        "\"tool\"",
    ] {
        assert!(!bytes.contains(absent), "{absent}");
    }
    assert_eq!(piece.built_at % 3600, 0);
    assert!(bytes.len() <= PIECE_MAX_BYTES);
    assert_eq!(PIECE_MAX_BYTES, 8 * 1024);
    assert_eq!(chat::PIECES_PER_DAY, 20);
    assert_eq!(
        chat::piece_path("alice", "019b", 1699999200),
        "people/alice/chat/2023/11/019b.json"
    );

    let tmp = tempfile::tempdir().unwrap();
    let team = TeamPaths::new(tmp.path(), "file:///nonexistent/team.git");
    // CH4 and CH8 wrote the arms: without a publishing key they stop before the clone.
    for (verb, said) in [
        (Verb::TeamCard(from), "no publishing key"),
        (Verb::ChatPiece(piece), "no publishing key"),
    ] {
        match run_verb(&team, "acct:gitea.example.org/alice", &verb, 1699999200) {
            Err(TeamError::Invalid(why)) => assert!(why.contains(said), "{why}"),
            other => panic!("{other:?}"),
        }
    }
    assert!(
        std::fs::read_dir(tmp.path()).unwrap().next().is_none(),
        "nothing was written"
    );
}
