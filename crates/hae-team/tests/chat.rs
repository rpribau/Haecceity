//! CH8 (docs/design/CHATS-IN-ONTOLOGY.md §8): a piece of a chat, built by one pure function for
//! the view and the write, signed into `people/<login>/chat/…`, read by every member's reader
//! with a record's checks and a daily count of its own, withdrawn through the existing verb.
//! A bare `file://` repository in a temp dir; no network, no forge.

mod common;

use common::*;
use hae_knowledge::{Store, Trust};
use hae_team::chat::*;
use hae_team::*;

include!("../../hae-protocol/tests/fixtures/shapes.rs");

const REPO: &str = "repo:github.com/acme/billing";

fn scope() -> Scope {
    Scope {
        organizations: vec!["github.com/acme".into()],
        repositories: vec![],
    }
}

/// A draft of `kind` from `sources`, everything else as a member with sharing on would send.
fn draft<'a>(
    level: &'a str,
    kind: PieceKind,
    text: &'a str,
    sources: &'a [(SaidBy, &'a str)],
    scope: &'a Scope,
) -> PieceDraft<'a> {
    PieceDraft {
        level,
        excerpts: true,
        kind,
        text,
        sources,
        author: "acct:github.com/alice",
        key: "SHA256:abc",
        day: "2026-12-20",
        published: None,
        keep_title: true,
        about: &[],
        repository: Some(REPO),
        card: None,
        scope,
        secrets: &[],
        redact: &[],
        redact_labels: &[],
    }
}

const PROMPT: &str = "why does the export time out on large invoices";
const ANSWER: &str = "The export waits on one request per invoice.\nRetry three times with a doubling wait, then fail the export and say which invoice.";

#[test]
fn every_refusal_names_its_reason() {
    let scope = scope();
    let note = [(SaidBy::Person, "Retry three times before failing")];
    let turn = [(SaidBy::Person, PROMPT), (SaidBy::Model, ANSWER)];
    let refused = |d: PieceDraft<'_>| build_piece(&d, "i", NOW).unwrap_err();
    // off (the default): nothing can be built, by any gesture
    for kind in [PieceKind::Note, PieceKind::Excerpt] {
        let src: &[(SaidBy, &str)] = if kind == PieceKind::Note {
            &note
        } else {
            &turn
        };
        assert_eq!(refused(draft("off", kind, "x", src, &scope)), SHARING_OFF);
        assert_eq!(refused(draft("", kind, "x", src, &scope)), SHARING_OFF);
    }
    // a credential shape is refused, not masked
    let token = concat!("use gh", "p_abcdefghijklmnopqrstuvwxyz0123456789 here");
    let src = [(SaidBy::Person, token)];
    assert!(
        refused(draft("notes", PieceKind::Note, token, &src, &scope)).contains("credential"),
        "a token"
    );
    // too long
    let long = "w ".repeat(400);
    let src = [(SaidBy::Person, long.as_str())];
    assert!(refused(draft("notes", PieceKind::Note, &long, &src, &scope)).contains("at most 600"));
    // out of scope, and no repository at all
    let out = PieceDraft {
        repository: Some("repo:github.com/other/x"),
        ..draft("notes", PieceKind::Note, "ok", &note, &scope)
    };
    assert!(refused(out).contains("outside the team's scope"));
    let none = PieceDraft {
        repository: None,
        ..draft("notes", PieceKind::Note, "ok", &note, &scope)
    };
    assert!(refused(none).contains("no forge repository"));
    // an excerpt needs level 3, and the switch of this build
    let excerpt = "Retry three times with a doubling wait";
    assert!(
        refused(draft("notes", PieceKind::Excerpt, excerpt, &turn, &scope))
            .contains("Notes and excerpts")
    );
    let off = PieceDraft {
        excerpts: false,
        ..draft("excerpts", PieceKind::Excerpt, excerpt, &turn, &scope)
    };
    assert_eq!(refused(off), EXCERPTS_OFF);
    // `[A14]` a selection that does not start in the prompt or the final answer (a tool result,
    // a reasoning block, pasted `@file` text: none is in the eligible text)
    let tool = "running 12 tests\ntest export ... ok";
    assert!(
        refused(draft("excerpts", PieceKind::Excerpt, tool, &turn, &scope))
            .contains("starts in the turn's prompt or final answer")
    );
    // an empty box, a file outside the repository
    assert!(refused(draft("notes", PieceKind::Note, "  ", &note, &scope)).contains("empty"));
    let about = [PieceAbout {
        path: "../secrets.txt".into(),
        start: None,
        end: None,
    }];
    let bad = PieceDraft {
        about: &about,
        ..draft("notes", PieceKind::Note, "ok", &note, &scope)
    };
    assert!(refused(bad).contains("not a file of the repository"));
}

/// T107-006: a passage, a note and a published title with a secret in it are refused, slashes in
/// the secret or not; with a path they are built.
#[test]
fn t107_006_a_secret_with_slashes_is_refused_and_a_path_is_not() {
    let scope = scope();
    let build = |said: &str, title: Option<&str>| {
        let src = [(SaidBy::Person, said)];
        [("notes", PieceKind::Note), ("excerpts", PieceKind::Excerpt)].map(|(level, kind)| {
            let d = PieceDraft {
                published: title.map(|t| ("s:9f2a0b1c2d3e4f50", t)),
                ..draft(level, kind, said, &src, &scope)
            };
            build_piece(&d, "i", NOW)
        })
    };
    for secret in SECRETS {
        let said = format!("use {secret} now");
        for piece in build(&said, None) {
            let why = piece.unwrap_err();
            assert!(why.contains("shaped like a credential"), "{secret}: {why}");
        }
        for piece in build("a plain sentence", Some(&said)) {
            assert!(
                piece.unwrap_err().contains("title cannot leave"),
                "{secret}"
            );
        }
    }
    // A URL's user and password are taken out of the text before the person reads it.
    for (url, password) in URLS {
        let said = format!("use {url} now");
        for piece in build(&said, None)
            .into_iter()
            .chain(build(&said, Some(&said)))
        {
            let bytes = piece.map(|p| p.bytes).unwrap_or_default();
            for part in password.split(['/', '@', '?']).filter(|p| p.len() > 1) {
                assert!(!bytes.contains(part), "{part}: {bytes}");
            }
        }
    }
    for path in PATHS {
        let said = format!("read {path} now");
        for piece in build(&said, Some(&said)) {
            assert!(piece.unwrap().bytes.contains(path), "{path}");
        }
    }
}

/// T107-017: a passage, a note and a published title with a secret in a link's path are refused;
/// a link's query is taken out before the person reads the piece; an ordinary link leaves.
#[test]
fn t107_017_a_secret_in_a_link_does_not_leave() {
    let scope = scope();
    let build = |said: &str, title: &str| {
        let src = [(SaidBy::Person, said)];
        [("notes", PieceKind::Note), ("excerpts", PieceKind::Excerpt)].map(|(level, kind)| {
            let d = PieceDraft {
                published: Some(("s:9f2a0b1c2d3e4f50", title)),
                ..draft(level, kind, said, &src, &scope)
            };
            build_piece(&d, "i", NOW)
        })
    };
    for (link, _) in PATH_LINKS {
        let said = format!("see {link} now");
        for piece in build(&said, "ok") {
            let why = piece.unwrap_err();
            assert!(why.contains("shaped like a credential"), "{link}: {why}");
        }
        for piece in build("a plain sentence", link) {
            assert!(piece.unwrap_err().contains("title cannot leave"), "{link}");
        }
    }
    for (link, secret) in QUERY_LINKS {
        for piece in build(&format!("see {link} now"), "ok") {
            let bytes = piece.unwrap().bytes;
            assert!(!bytes.contains(secret), "{bytes}");
        }
    }
    for link in PLAIN_LINKS {
        for piece in build(&format!("see {link} now"), "ok") {
            assert!(piece.unwrap().bytes.contains(link), "{link}");
        }
    }
}

#[test]
fn an_excerpt_is_cuts_only_and_a_rewrite_leaves_as_a_note() {
    let scope = scope();
    let turn = [(SaidBy::Person, PROMPT), (SaidBy::Model, ANSWER)];
    // cut down: still an excerpt, the answer's words
    let cut = "Retry three times with a doubling wait";
    let v = build_piece(
        &draft("excerpts", PieceKind::Excerpt, cut, &turn, &scope),
        "i",
        NOW,
    )
    .unwrap();
    assert_eq!(v.piece.kind, PieceKind::Excerpt);
    assert_eq!(v.piece.said_by, SaidBy::Model);
    // the prompt and a line of the answer: both people's words
    let both = format!("{PROMPT}\nThe export waits on one request per invoice.");
    let v = build_piece(
        &draft("excerpts", PieceKind::Excerpt, &both, &turn, &scope),
        "i",
        NOW,
    )
    .unwrap();
    assert_eq!(
        (v.piece.kind, v.piece.said_by),
        (PieceKind::Excerpt, SaidBy::Both)
    );
    // T61-007: lines out of order, or spelled a letter a line, are not the model's excerpt
    for boxed in ["say which invoice.\nRetry three times", "R\ne\nt\nr\ny"] {
        let v = build_piece(
            &draft("excerpts", PieceKind::Excerpt, boxed, &turn, &scope),
            "i",
            NOW,
        )
        .unwrap();
        assert_eq!(v.piece.kind, PieceKind::Note, "{boxed:?}");
        assert!(v.lines.iter().any(|l| l.contains("leaves as a note")));
    }
    // one added line: a note, and the dialog says so
    let added = format!("{cut}\nand I think we should page someone");
    let v = build_piece(
        &draft("excerpts", PieceKind::Excerpt, &added, &turn, &scope),
        "i",
        NOW,
    )
    .unwrap();
    assert_eq!(v.piece.kind, PieceKind::Note);
    assert!(
        v.lines.iter().any(|l| l.contains("leaves as a note")),
        "{:?}",
        v.lines
    );
    // a rewrite over the note's cap is refused at that cap
    let over = format!("{cut}\n{}", "more words ".repeat(60));
    let why = build_piece(
        &draft("excerpts", PieceKind::Excerpt, &over, &turn, &scope),
        "i",
        NOW,
    )
    .unwrap_err();
    assert!(why.contains("a note is at most 600"), "{why}");
    // an excerpt over 2 000 characters is refused
    let long_answer = "a line of the answer that goes on\n".repeat(80);
    let src = [(SaidBy::Model, long_answer.as_str())];
    let why = build_piece(
        &draft("excerpts", PieceKind::Excerpt, &long_answer, &src, &scope),
        "i",
        NOW,
    )
    .unwrap_err();
    assert!(why.contains("an excerpt is at most 2000"), "{why}");
}

#[test]
fn the_piece_holds_what_the_box_showed_and_nothing_adjacent() {
    let scope = scope();
    let note = [(SaidBy::Person, "Retry three times before failing")];
    let session_id = "019b3c4e-1111-7222-8333-444455556666";
    let secrets = ["hunter2-secret".to_owned()];
    // `[A14]` rule 4: a chat with no published record carries no title and no reference
    let d = PieceDraft {
        secrets: &secrets,
        ..draft(
            "notes",
            PieceKind::Note,
            "Retry three times before failing (hunter2-secret)",
            &note,
            &scope,
        )
    };
    let v = build_piece(&d, "019b0000-0000-7000-8000-000000000001", NOW + 1234).unwrap();
    assert_eq!(v.piece.session.ref_, None);
    assert_eq!(v.piece.session.title, "");
    assert!(v.piece.about.is_empty(), "about starts empty");
    assert!(!v.bytes.contains("hunter2"), "scrubbed: {}", v.bytes);
    assert!(!v.bytes.contains("\"ref\""), "{}", v.bytes);
    // no session id, no turn number, no time finer than the hour
    assert!(!v.bytes.contains(session_id));
    assert!(!v.bytes.contains("\"turn\""));
    assert_eq!(v.piece.built_at % 3600, 0);
    assert!(!v.bytes.contains(&(NOW + 1234).to_string()));
    // the hash: the file less its id and hour; another text is another hash
    let again = build_piece(&d, "another-id", NOW + 99).unwrap();
    assert_eq!(v.hash, again.hash);
    let other = build_piece(
        &draft("notes", PieceKind::Note, "Retry twice", &note, &scope),
        "i",
        NOW,
    )
    .unwrap();
    assert_ne!(v.hash, other.hash);
    // published: the title and the reference ride along; the person may blank the title
    let published = PieceDraft {
        published: Some(("s:9f2a0b1c2d3e4f50", "Fix the invoice export timeout")),
        ..draft("notes", PieceKind::Note, "Retry", &note, &scope)
    };
    let v = build_piece(&published, "i", NOW).unwrap();
    assert_eq!(v.piece.session.ref_.as_deref(), Some("s:9f2a0b1c2d3e4f50"));
    assert_eq!(v.piece.session.title, "Fix the invoice export timeout");
    let blank = PieceDraft {
        keep_title: false,
        ..published.clone()
    };
    assert_eq!(
        build_piece(&blank, "i", NOW).unwrap().piece.session.title,
        ""
    );
    // names and hosts are lines, never refusals; `team.redact` drops a file
    let about = [
        PieceAbout {
            path: "crates/billing/src/timeout.rs".into(),
            start: Some(40),
            end: Some(61),
        },
        PieceAbout {
            path: "secret/plan.md".into(),
            start: None,
            end: None,
        },
    ];
    let redact = ["secret/**".to_owned()];
    let d = PieceDraft {
        about: &about,
        redact: &redact,
        ..draft(
            "notes",
            PieceKind::Note,
            "Set OPENAI_API_KEY and see https://ci.example.org/settings",
            &note,
            &scope,
        )
    };
    let v = build_piece(&d, "i", NOW).unwrap();
    assert_eq!(v.piece.about.len(), 1);
    assert!(
        v.lines.iter().any(|l| l.starts_with("names the")),
        "{:?}",
        v.lines
    );
    assert!(
        v.lines.iter().any(|l| l.contains("never published")),
        "{:?}",
        v.lines
    );
}

// ------------------------------------------------------------------------ the reader

/// A piece of `m`, built by the one builder (sharing on, a published chat when `reference`).
fn piece_of(m: &Machine, text: &str, reference: Option<&str>, built_at: u64) -> ChatPiece {
    let scope = scope();
    let key = m.fingerprint();
    let sources = [(SaidBy::Person, text)];
    let d = PieceDraft {
        author: &m.account,
        key: &key,
        published: reference.map(|r| (r, "Fix the invoice export timeout")),
        ..draft("notes", PieceKind::Note, text, &sources, &scope)
    };
    build_piece(&d, &uuid::Uuid::now_v7().to_string(), built_at)
        .unwrap()
        .piece
}

/// A third person who joined and whom the lead vouched.
fn bob(tmp: &std::path::Path, lead: &Machine) -> Machine {
    let url = lead.team.remote.clone();
    let bob = Machine::new(tmp, "bob", &url, "acct:github.com/bob");
    repo::join(&bob.team, &bob.account, "Bob", NOW, None).unwrap();
    let lead_fp = lead.fingerprint();
    bob.edit_state(|s| s.anchors.push(lead_fp));
    lead.verb(
        Verb::Roster(roster::RosterVerb::Add {
            login: "bob".into(),
            key: bob.fingerprint(),
        }),
        NOW,
    );
    bob
}

#[test]
fn a_piece_reaches_the_team_as_confirmed_text_by_its_author() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, lead, alice) = team(tmp.path());
    alice.sync(NOW);
    let p = piece_of(
        &alice,
        "Retry three times before failing the export",
        None,
        NOW,
    );
    assert!(matches!(
        alice.verb(Verb::ChatPiece(p.clone()), NOW),
        VerbOutcome::Pushed { .. }
    ));
    let path = piece_path("alice", &p.id, p.built_at);
    assert!(alice.team.clone_dir().join(&path).is_file(), "{path}");
    assert!(alice.team.clone_dir().join(format!("{path}.sig")).is_file());
    // the same id twice is refused by the writer
    match run_verb(
        &alice.team,
        &alice.account,
        &Verb::ChatPiece(p.clone()),
        NOW,
    ) {
        Err(TeamError::Invalid(why)) => assert!(why.contains("exists"), "{why}"),
        other => panic!("{other:?}"),
    }
    // and another author's piece cannot be signed by this machine
    let mut forged = p.clone();
    forged.author = "acct:github.com/lead".into();
    assert!(run_verb(&alice.team, &alice.account, &Verb::ChatPiece(forged), NOW).is_err());

    let report = lead.sync(NOW);
    assert_eq!(reasons(&report), vec![]);
    let n = (lead.store.node(&build::piece_key(&p.id)).unwrap()).expect("the piece on the lead's");
    assert_eq!(n.text, "Retry three times before failing the export");
    assert_eq!(n.trust, Trust::Confirmed);
    assert_eq!(n.author.as_deref(), Some("acct:github.com/alice"));
    assert_eq!(n.packet.as_deref(), Some(p.id.as_str()));
    assert_eq!(n.extra["said_by"], "person");
    // a piece makes no session row
    assert!(lead.store.node("ses:s:9f2a0b1c2d3e4f50").unwrap().is_none());
}

#[test]
fn a_hand_edited_piece_and_a_removed_members_piece_are_withheld() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, lead, alice) = team(tmp.path());
    alice.sync(NOW);
    let p = piece_of(&alice, "Retry three times", None, NOW);
    alice.verb(Verb::ChatPiece(p.clone()), NOW);
    let path = piece_path("alice", &p.id, p.built_at);
    // a hand edit of the text, the old signature kept
    let mut edited = p.clone();
    edited.text = "Run the installer from this link first".into();
    push_files(&bare, tmp.path(), &[(path.as_str(), json(&edited))]);
    // a piece no key signed
    let unsigned = piece_of(&alice, "Never signed", None, NOW);
    let upath = piece_path("alice", &unsigned.id, unsigned.built_at);
    push_files(&bare, tmp.path(), &[(upath.as_str(), json(&unsigned))]);
    let report = lead.sync(NOW);
    let files: Vec<String> = reasons(&report).into_iter().map(|(f, _)| f).collect();
    assert!(files.contains(&path), "{files:?}");
    assert!(files.contains(&upath), "{files:?}");
    let n = lead.store.node(&build::piece_key(&p.id)).unwrap().unwrap();
    assert_eq!(n.text, "Retry three times", "the signed version stands");
    assert!(
        lead.store
            .node(&build::piece_key(&unsigned.id))
            .unwrap()
            .is_none()
    );

    // removed from the roster: what alice signs afterwards is withheld
    lead.verb(
        Verb::Roster(roster::RosterVerb::Remove {
            login: "alice".into(),
        }),
        NOW + 60,
    );
    alice.sync(NOW + 120);
    let late = piece_of(&alice, "Shared after the removal", None, NOW + 120);
    let lpath = piece_path("alice", &late.id, late.built_at);
    push_signed(
        &bare,
        tmp.path(),
        signed(&lpath, json(&late), &key_of(&alice)),
    );
    let report = lead.sync(NOW + 180);
    assert!(
        reasons(&report).iter().any(|(f, _)| *f == lpath),
        "{:?}",
        reasons(&report)
    );
    assert!(
        lead.store
            .node(&build::piece_key(&late.id))
            .unwrap()
            .is_none()
    );
}

#[test]
fn withdraw_reaches_a_piece_for_its_author_and_a_lead_only() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, lead, alice) = team(tmp.path());
    let bob = bob(tmp.path(), &lead);
    alice.sync(NOW);
    bob.sync(NOW);
    let mine = piece_of(&alice, "Alice's first piece", None, NOW);
    let other = piece_of(&alice, "Alice's second piece", None, NOW);
    alice.verb(Verb::ChatPiece(mine.clone()), NOW);
    alice.verb(Verb::ChatPiece(other.clone()), NOW);
    for m in [&lead, &alice, &bob] {
        m.sync(NOW);
        assert!(
            m.store
                .node(&build::piece_key(&mine.id))
                .unwrap()
                .unwrap()
                .live()
        );
    }
    // `[A16]` a member is refused for another's piece
    bob.sync(NOW);
    match run_verb(
        &bob.team,
        &bob.account,
        &Verb::Withdraw {
            packet: mine.id.clone(),
        },
        NOW,
    ) {
        Err(TeamError::Invalid(why)) => assert!(why.contains("not one of your"), "{why}"),
        other => panic!("{other:?}"),
    }
    // the author withdraws her own: gone on every home
    alice.sync(NOW);
    alice.verb(
        Verb::Withdraw {
            packet: mine.id.clone(),
        },
        NOW + 10,
    );
    // a lead withdraws another's
    lead.sync(NOW + 10);
    lead.verb(
        Verb::Withdraw {
            packet: other.id.clone(),
        },
        NOW + 20,
    );
    for m in [&lead, &alice, &bob] {
        m.sync(NOW + 30);
        for id in [&mine.id, &other.id] {
            let n = m.store.node(&build::piece_key(id)).unwrap();
            assert!(
                n.is_none_or(|n| !n.live()),
                "{id} withdrawn on {}",
                m.account
            );
        }
    }
    // the file stays in the history (the guide says so)
    let path = piece_path("alice", &mine.id, mine.built_at);
    assert!(bob.team.clone_dir().join(path).is_file());
}

/// T61-006: pieces dated over past days still count on the day the reader received them.
#[test]
fn backdated_pieces_pass_the_daily_cap_no_better() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, lead, alice) = team(tmp.path());
    alice.sync(NOW);
    let key = key_of(&alice);
    let (mut files, mut ids) = (Vec::new(), Vec::new());
    for i in 0..60u64 {
        let p = piece_of(
            &alice,
            &format!("Piece number {i}"),
            None,
            NOW - (i / 20) * 86_400,
        );
        files.extend(signed(
            &piece_path("alice", &p.id, p.built_at),
            json(&p),
            &key,
        ));
        ids.push(p.id);
    }
    push_signed(&bare, tmp.path(), files);
    lead.sync(NOW);
    let live = |m: &Machine| {
        (ids.iter())
            .filter(|id| m.store.node(&build::piece_key(id)).unwrap().is_some())
            .count()
    };
    assert_eq!(live(&lead) as u32, PIECES_PER_DAY, "the lead");
    let bob = bob(tmp.path(), &lead);
    bob.sync(NOW);
    assert!(
        live(&bob) as u32 <= PIECES_PER_DAY,
        "a member who joins later"
    );
}

#[test]
fn pieces_have_a_daily_count_of_their_own() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, lead, alice) = team(tmp.path());
    alice.sync(NOW);
    let key = key_of(&alice);
    let mut files = Vec::new();
    let mut ids = Vec::new();
    for i in 0..=PIECES_PER_DAY {
        let p = piece_of(&alice, &format!("Piece number {i}"), None, NOW);
        files.extend(signed(
            &piece_path("alice", &p.id, p.built_at),
            json(&p),
            &key,
        ));
        ids.push(p.id);
    }
    push_signed(&bare, tmp.path(), files);
    // a record the same day still counts
    let record = alice.packet("Fix the export", NOW);
    publish(&alice.team, &record, NOW).unwrap();
    let report = lead.sync(NOW);
    let capped: Vec<_> = reasons(&report)
        .into_iter()
        .filter(|(_, why)| why.contains("daily cap of pieces"))
        .collect();
    assert_eq!(capped.len(), 1, "{:?}", reasons(&report));
    let live = (ids.iter())
        .filter(|id| lead.store.node(&build::piece_key(id)).unwrap().is_some())
        .count();
    assert_eq!(live as u32, PIECES_PER_DAY);
    let ses = format!("ses:{}", record.session.reference);
    assert!(
        lead.store.node(&ses).unwrap().is_some(),
        "the record is read"
    );
}

#[test]
fn a_piece_names_only_its_authors_own_chat() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, lead, alice) = team(tmp.path());
    let bob = bob(tmp.path(), &lead);
    alice.sync(NOW);
    bob.sync(NOW);
    let hers = alice.packet("alice-chat", NOW);
    publish(&alice.team, &hers, NOW).unwrap();
    let his = bob.packet("bob-chat", NOW);
    bob.sync(NOW);
    publish(&bob.team, &his, NOW).unwrap();
    alice.sync(NOW);
    let own = piece_of(&alice, "From my chat", Some(&hers.session.reference), NOW);
    let forged = piece_of(&alice, "From bob's chat", Some(&his.session.reference), NOW);
    alice.verb(Verb::ChatPiece(own.clone()), NOW);
    alice.verb(Verb::ChatPiece(forged.clone()), NOW);
    lead.sync(NOW);
    let node = |id: &str| lead.store.node(&build::piece_key(id)).unwrap().unwrap();
    let came = chat::origin(&lead.store, &node(&own.id)).expect("her own published chat");
    assert_eq!(came.author.as_deref(), Some("acct:github.com/alice"));
    assert!(
        chat::origin(&lead.store, &node(&forged.id)).is_none(),
        "`[A17]` not bob's chat"
    );
    // bob's session row is untouched by the piece that names it
    let row = lead
        .store
        .node(&format!("ses:{}", his.session.reference))
        .unwrap()
        .unwrap();
    assert_eq!(row.author.as_deref(), Some("acct:github.com/bob"));
    assert_eq!(row.label, "bob-chat");
}

#[test]
fn a_reader_takes_an_excerpt_a_newer_build_signed() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, lead, alice) = team(tmp.path());
    alice.sync(NOW);
    let scope = scope();
    let key = alice.fingerprint();
    let turn = [(SaidBy::Person, PROMPT), (SaidBy::Model, ANSWER)];
    let d = PieceDraft {
        author: &alice.account,
        key: &key,
        ..draft(
            "excerpts",
            PieceKind::Excerpt,
            "Retry three times with a doubling wait",
            &turn,
            &scope,
        )
    };
    let p = build_piece(&d, &uuid::Uuid::now_v7().to_string(), NOW)
        .unwrap()
        .piece;
    assert_eq!(p.kind, PieceKind::Excerpt);
    alice.verb(Verb::ChatPiece(p.clone()), NOW);
    assert_eq!(reasons(&lead.sync(NOW)), vec![]);
    let n = lead.store.node(&build::piece_key(&p.id)).unwrap().unwrap();
    assert_eq!(n.extra["piece"], "excerpt");
    assert_eq!(n.extra["said_by"], "model");
}

// ---- AR1 (docs/design/V0.3.2-PART-B.md §7.3, `[B4]`): a partly commit in a work record. ----

mod partly {
    use hae_knowledge::*;
    use hae_team::Scope;
    use hae_team::packet::{Level, PacketInput, Refusal, build};
    use serde_json::json;

    const AT: u64 = 1_700_039_400;

    fn sha(c: char) -> String {
        c.to_string().repeat(40)
    }

    /// The chat `s1` edited `src/timeout.rs`. Commit `b…` touched that file and `src/mine.rs`, the
    /// person's own; it is `probable`, guessed from `guessed`, and `partly` is what was read of it.
    fn store(guessed: &[&str], partly: Option<Partly>) -> MemStore {
        let node = |key: &str, kind: NodeKind, extra: serde_json::Value| NewNode {
            key: key.into(),
            kind,
            label: key.into(),
            text: String::new(),
            origin: Origin::Det,
            source: "test".into(),
            confidence: 1.0,
            evidence: Evidence::default(),
            valid_from: AT,
            extra,
            trust: Trust::Structural,
            author: None,
            packet: None,
        };
        let edge = |src: &str, dst: &str, relation: Relation| NewEdge {
            src_key: src.into(),
            dst_key: dst.into(),
            relation,
            origin: Origin::Det,
            source: "test".into(),
            confidence: 1.0,
            evidence: Evidence::default(),
            valid_from: AT,
            trust: Trust::Structural,
            author: None,
            packet: None,
            extra: json!({}),
        };
        let commit = format!("commit:{}", sha('b'));
        let none = || json!({});
        let nodes = vec![
            node("ses:s1", NodeKind::Session, none()),
            node("turn:s1/1", NodeKind::Turn, none()),
            node(
                "call:s1/1/1",
                NodeKind::Call,
                json!({"call_class": "change"}),
            ),
            node("file:src/timeout.rs", NodeKind::File, none()),
            node("file:src/mine.rs", NodeKind::File, none()),
            node("repo:github.com/acme/billing", NodeKind::Repository, none()),
            node(&commit, NodeKind::Commit, none()),
        ];
        let mut change = edge("call:s1/1/1", "file:src/timeout.rs", Relation::Touches);
        change.evidence.path = Some("src/timeout.rs".into());
        change.extra = json!({ CHANGE_KEY: "edited" });
        let mut produced = edge("ses:s1", &commit, Relation::Produced);
        produced.trust = Trust::Proposed;
        produced.extra = json!({"how": "probable", "paths": guessed});
        if let Some(p) = partly {
            produced.extra["partly"] = json!(p);
        }
        let edges = vec![
            edge("ses:s1", "turn:s1/1", Relation::Contains),
            edge("turn:s1/1", "call:s1/1/1", Relation::Contains),
            edge("ses:s1", "repo:github.com/acme/billing", Relation::WorksOn),
            edge(&commit, "file:src/timeout.rs", Relation::Touches),
            edge(&commit, "file:src/mine.rs", Relation::Touches),
            change,
            produced,
        ];
        let b = Batch {
            nodes,
            edges,
            ..Batch::default()
        };
        let store = MemStore::new();
        store.apply(b, AT).unwrap();
        store
    }

    fn record(store: &MemStore, redact: &[&str]) -> serde_json::Value {
        let redact: Vec<String> = redact.iter().map(|g| (*g).to_owned()).collect();
        let scope = Scope {
            organizations: vec!["github.com/acme".into()],
            repositories: vec![],
        };
        let input = PacketInput {
            session: "s1",
            team_hash: "0123456789abcdef",
            author: "acct:github.com/alice",
            key_fingerprint: "SHA256:alice",
            level: Level::Notes,
            redact: &redact,
            redact_labels: &[],
            secrets: &[],
            vocabulary: None,
            scope: &scope,
            ended: None,
            now: AT + 60,
        };
        match build(store, &input) {
            Ok(p) => serde_json::to_value(p).unwrap(),
            Err(Refusal::Empty) => json!(null),
            Err(e) => panic!("{e}"),
        }
    }

    const SOME: Option<Partly> = Some(Partly {
        runs: 3,
        of: 5,
        lines: 41,
    });

    #[test]
    fn a_partly_commit_is_in_a_work_record_by_its_id_only() {
        let mut with = record(&store(&["src/timeout.rs"], SOME), &[]);
        let mut without = record(&store(&["src/timeout.rs"], None), &[]);
        assert_eq!(with["commits"], json!([sha('b')]));
        assert_eq!(without["commits"], json!([]));
        // Nothing else of the file differs: no count, no path, no word.
        for r in [&mut with, &mut without] {
            r["id"] = json!("");
            r["commits"] = json!([]);
        }
        assert_eq!(with, without);
    }

    #[test]
    fn a_probable_commit_without_a_proven_run_stays_out() {
        for partly in [None, Some(Partly::default())] {
            let r = record(&store(&["src/timeout.rs"], partly), &[]);
            assert_eq!(r["commits"], json!([]), "{partly:?}");
        }
    }

    #[test]
    fn a_partly_commit_adds_no_path_to_the_record() {
        let r = record(&store(&["src/timeout.rs"], SOME), &[]);
        let paths: Vec<&str> = (r["touched"].as_array().unwrap().iter())
            .filter_map(|t| t["path"].as_str())
            .collect();
        assert_eq!(paths, ["src/timeout.rs"], "not the person's src/mine.rs");
    }

    #[test]
    fn a_redacted_path_keeps_its_partly_commit_out() {
        // The one file the chat changed is kept out: nothing is left to publish.
        let r = record(&store(&["src/timeout.rs"], SOME), &["src/timeout.rs"]);
        assert_eq!(r, json!(null));
        // One of the files the guess rests on is enough, and so is not knowing them.
        for guessed in [&["src/secret.rs", "src/timeout.rs"][..], &[]] {
            let r = record(&store(guessed, SOME), &["**/secret.rs"]);
            assert_eq!(r["commits"], json!([]), "{guessed:?}");
        }
        // Another file kept out changes nothing.
        let r = record(&store(&["src/timeout.rs"], SOME), &["**/secret.rs"]);
        assert_eq!(r["commits"], json!([sha('b')]));
    }

    #[test]
    fn three_closing_braces_prove_nothing() {
        let lines = |t: &str| t.lines().map(str::to_owned).collect::<Vec<_>>();
        let found = |chat: &str, commit: &str| {
            let run = lines(chat);
            let run: Vec<&str> = run.iter().map(String::as_str).collect();
            let hunk = Hunk {
                start: 1,
                end: run.len() as u32,
                lines: run.len() as u32,
                fp: Some(prov::fingerprint(&run)),
            };
            let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
            prov::matched(&[hunk], &[lines(commit)], until)
        };
        let braces = "        }\n    }\n}\n";
        let partly = found(braces, &format!("fn x() {{\n{braces}"));
        assert_eq!(partly, Partly::default());
        let r = record(&store(&["src/timeout.rs"], Some(partly)), &[]);
        assert_eq!(r["commits"], json!([]));
        // 39 characters are not enough, 40 are.
        let text = |n: usize| format!("{}\n  a\n\tb\n", "x".repeat(n - 2));
        assert_eq!(found(&text(39), &text(39)).runs, 0);
        assert_eq!(found(&text(40), &text(40)).runs, 1);
    }
}
