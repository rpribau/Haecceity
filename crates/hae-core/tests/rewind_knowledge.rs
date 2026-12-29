//! Going back in a chat (docs/design/REWIND.md §6.3 to §6.5, §12.1 RW3): what the knowledge core,
//! its journal and the notes hold after it, and after `/redo`. The chat is written as the engine
//! writes it (session file, trace, journal); [`take_from`] stands for RW2's journal rewrite. The
//! team's half is in `src/team.rs`. Temp dirs only; no model.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use hae_core::chat_read::show_turn;
use hae_core::knowledge::{CallFacts, KnowledgeCore, Options};
use hae_core::{Session, SessionStore, TraceRecord, notes};
use hae_knowledge::journal::{Line, journal_path, read};
use hae_knowledge::*;
use hae_protocol::Message;
use serde_json::json;

const ID: &str = "ses_back";

struct Chat {
    dir: tempfile::TempDir,
    core: Arc<KnowledgeCore>,
    store: Arc<dyn Store>,
    /// What each turn is about, a word found nowhere else.
    words: Vec<&'static str>,
}

fn root(dir: &Path) -> PathBuf {
    dir.join("project")
}

fn sessions(dir: &Path) -> SessionStore {
    SessionStore {
        dir: dir.join("sessions"),
    }
}

fn core_on(
    dir: &Path,
    store: Arc<dyn Store>,
    tier: Option<Arc<dyn ModelTier>>,
) -> Arc<KnowledgeCore> {
    let options = Options {
        config: hae_config::KnowledgeConfig::default(),
        project_root: root(dir),
        data_dir: Some(dir.to_path_buf()),
        sessions: Some(sessions(dir)),
        secrets: Vec::new(),
    };
    let (events, _rx) = tokio::sync::mpsc::channel(1024);
    KnowledgeCore::new(store, options, events, tier)
}

fn write_journal(dir: &Path, lines: &[Line]) {
    let path = journal_path(dir, ID).unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut text = "{\"v\":1}\n".to_owned();
    for l in lines {
        text.push_str(&format!("{}\n", serde_json::to_string(l).unwrap()));
    }
    std::fs::write(path, text).unwrap();
}

fn journal(dir: &Path) -> Vec<Line> {
    read(&journal_path(dir, ID).unwrap())
}

/// The journal without every line from the first turn at or after `cut`: what it took.
fn take_from(dir: &Path, cut: u32) -> Vec<Line> {
    let mut lines = journal(dir);
    let at = (lines.iter())
        .position(|l| matches!(l, Line::Turn { message, .. } if *message >= cut))
        .unwrap_or(lines.len());
    let taken = lines.split_off(at);
    write_journal(dir, &lines);
    taken
}

fn numbers(lines: &[Line]) -> Vec<u32> {
    (lines.iter())
        .filter_map(|l| match l {
            Line::Turn { turn, .. } => Some(*turn),
            _ => None,
        })
        .collect()
}

fn session(dir: &Path, words: &[&str]) -> Session {
    let messages = (words.iter())
        .flat_map(|w| {
            [
                Message::user(format!("please {w} it")),
                Message::Assistant {
                    content: Some(format!("did the {w}")),
                    reasoning: None,
                    tool_calls: Vec::new(),
                },
            ]
        })
        .collect();
    Session {
        id: ID.into(),
        agent: "build".into(),
        model: "m".into(),
        project: Some(root(dir)),
        title: Some("Export work".into()),
        created_at: 100,
        updated_at: 100,
        messages,
        ..Session::default()
    }
}

/// Turn `n` edited `src/f<n>.rs` with its call `n`.
fn call(n: u32) -> TraceRecord {
    serde_json::from_value(json!({
        "kind": "call", "turn": n, "step": 1, "seq": n, "call_id": format!("c{n}"),
        "tool": "edit", "class": "change", "paths": [format!("src/f{n}.rs")], "programs": [],
        "command": null, "exit": {"code": 0}, "error_text": false, "truncated": false,
        "duration_ms": 1, "tree": null, "lsp_errors": 0, "child": null,
    }))
    .unwrap()
}

fn lines_of(turn: u32, message: u32) -> [Line; 2] {
    [
        Line::Turn { turn, message },
        Line::Change {
            turn,
            seq: turn,
            path: format!("src/f{turn}.rs"),
            kind: ChangeKind::Edited,
            hunks: vec![],
        },
    ]
}

/// The chat of `words`, a turn each, on disk and read by a start build.
async fn chat(words: &[&'static str], store: impl FnOnce(&Path) -> Arc<dyn Store>) -> Chat {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root(dir.path())).unwrap();
    std::fs::create_dir_all(dir.path().join("traces")).unwrap();
    sessions(dir.path())
        .save(&session(dir.path(), words))
        .unwrap();
    let turns = 1..=words.len() as u32;
    let trace: Vec<String> = (turns.clone())
        .map(|n| serde_json::to_string(&call(n)).unwrap())
        .collect();
    std::fs::write(
        dir.path().join("traces").join(format!("{ID}.jsonl")),
        trace.join("\n"),
    )
    .unwrap();
    let lines: Vec<Line> = turns.flat_map(|n| lines_of(n, 2 * (n - 1))).collect();
    write_journal(dir.path(), &lines);
    let store = store(dir.path());
    let core = core_on(dir.path(), store.clone(), None);
    core.build(None);
    core.settled().await;
    Chat {
        dir,
        core,
        store,
        words: words.to_vec(),
    }
}

fn mem(_: &Path) -> Arc<dyn Store> {
    Arc::new(MemStore::new())
}

fn sqlite(dir: &Path) -> Arc<dyn Store> {
    KnowledgeCore::open(
        &hae_config::KnowledgeConfig::default(),
        None,
        &root(dir),
        Some(dir),
    )
    .unwrap()
}

impl Chat {
    /// Back to before turn `n`, as the engine does it: the file first, then the core.
    async fn back(&self, n: u32) -> Vec<Line> {
        let dir = self.dir.path().to_path_buf();
        let kept = session(&dir, &self.words[..n as usize - 1]);
        sessions(&dir).save(&kept).unwrap();
        let cut = 2 * (n - 1);
        let taken = Arc::new(Mutex::new(Vec::new()));
        let out = taken.clone();
        self.core
            .went_back(ID, cut, move || {
                let lines = take_from(&dir, cut);
                let turns = numbers(&lines);
                *out.lock().unwrap() = lines;
                turns
            })
            .await
            .unwrap();
        std::mem::take(&mut *taken.lock().unwrap())
    }

    fn live(&self, key: &str) -> bool {
        self.store.node(key).unwrap().is_some_and(|n| n.live())
    }

    fn turn(&self, n: u32) -> bool {
        self.live(&format!("turn:{ID}/{n}"))
    }

    fn call(&self, n: u32) -> bool {
        self.live(&format!("call:{ID}/{n}/{n}"))
    }

    fn said(&self, query: Query) -> String {
        format!("{:?}", self.core.answer(&query))
    }

    fn find(&self, text: &str) -> String {
        self.said(Query::Find {
            text: text.into(),
            kinds: Vec::new(),
            limit: None,
            scope: Scope::Project,
        })
    }

    fn show(&self, n: u32) -> Result<String, String> {
        let dir = self.dir.path();
        let key = format!("turn:{ID}/{n}");
        show_turn(&sessions(dir), dir, &root(dir), &key, &[]).map(|t| t.text)
    }
}

#[tokio::test]
async fn find_recent_and_made_no_longer_show_a_turn_that_left() {
    for store in [mem, sqlite] {
        let c = chat(&["alphaone", "bravotwo", "charliethree"], store).await;
        let third = format!("turn:{ID}/3");
        let recent = || {
            c.said(Query::Recent {
                name: "file:src/f3.rs".into(),
                limit: None,
            })
        };
        assert!(c.find("charliethree").contains(&third), "it was there");
        assert!(recent().contains(ID), "{}", recent());
        assert_eq!(c.store.made("src/f3.rs", 5).unwrap().chats.len(), 1);
        c.back(3).await;
        for said in [c.find("charliethree"), recent()] {
            assert!(!said.contains(ID) && !said.contains("did the"), "{said}");
        }
        assert!(c.store.made("src/f3.rs", 5).unwrap().chats.is_empty());
        assert_eq!(c.store.made("src/f2.rs", 5).unwrap().chats.len(), 1);
        assert!(c.find("bravotwo").contains(&format!("turn:{ID}/2")));
        assert!(!c.turn(3) && !c.call(3) && c.turn(2) && c.call(2));
    }
}

#[tokio::test]
async fn show_turn_of_a_turn_that_left_is_refused_and_never_shows_another_turns_text() {
    let c = chat(&["alphaone", "bravotwo", "charliethree"], mem).await;
    assert!(c.show(3).unwrap().contains("charliethree"));
    c.back(2).await;
    for n in [2, 3] {
        let refused = c.show(n).unwrap_err();
        assert!(refused.contains("is not one of them"), "{refused}");
    }
    assert!(c.show(1).unwrap().contains("alphaone"));
    // The next turn takes the number, in the core's own count too, and is what the number shows.
    let mut s = session(c.dir.path(), &["alphaone"]);
    c.core.turn_started(&s, None, "please deltafour it");
    s.messages.push(Message::user("please deltafour it"));
    sessions(c.dir.path()).save(&s).unwrap();
    assert_eq!(numbers(&journal(c.dir.path())), [1, 2]);
    let shown = c.show(2).unwrap();
    assert!(
        shown.contains("deltafour") && !shown.contains("bravotwo"),
        "{shown}"
    );
    assert!(c.show(3).is_err());
}

fn note_on(c: &Chat, turn: u32, text: &str) -> notes::Note {
    let new = notes::NewNote {
        text: text.into(),
        session: Some(ID.into()),
        turn: Some(turn),
        suggested_by: None,
    };
    let note = notes::save(&notes_file(c), new, &[], 100).unwrap();
    notes::set_card(&notes_file(c), &note.id, "card:t/1").unwrap()
}

fn notes_file(c: &Chat) -> PathBuf {
    notes::path(c.dir.path(), &root(c.dir.path()))
}

/// The turn the store's row of `note` names, and its live edges' relations and other ends.
fn row(c: &Chat, note: &notes::Note) -> (Option<u32>, Vec<(Relation, String)>) {
    let node = (c.store.node(&format!("mem:note/{}", note.id)).unwrap()).unwrap();
    let mut ends: Vec<(Relation, String)> = (c.store.edges_of(node.id).unwrap().iter())
        .map(|e| {
            let to = c.store.node_by_id(e.dst).unwrap().unwrap();
            (e.relation, to.key)
        })
        .collect();
    ends.sort_by(|a, b| a.1.cmp(&b.1));
    (node.evidence.turn, ends)
}

#[tokio::test]
async fn a_note_of_a_turn_that_left_keeps_its_text_and_loses_its_turn() {
    let c = chat(&["alphaone", "bravotwo", "charliethree"], mem).await;
    let kept = note_on(&c, 1, "Keep the first");
    let left = note_on(&c, 3, "Retry three times");
    c.core.build(None);
    c.core.settled().await;
    let card = (Relation::Links, "card:t/1".to_owned());
    let of_turn = |n: u32| (Relation::Records, format!("turn:{ID}/{n}"));
    assert_eq!(row(&c, &left), (Some(3), vec![card.clone(), of_turn(3)]));
    let turns = numbers(&c.back(3).await);
    let unlinked = notes::unlink_turns(&notes_file(&c), ID, &turns).unwrap();
    assert_eq!(unlinked, [(left.id.clone(), 3)]);
    let of = |id: &str| {
        let all = notes::read(&notes_file(&c));
        all.into_iter().find(|n| n.id == id).unwrap()
    };
    let now = of(&left.id);
    assert_eq!(
        (now.text.as_str(), now.session.as_deref(), now.turn),
        ("Retry three times", Some(ID), None)
    );
    assert_eq!(now.card.as_deref(), Some("card:t/1"));
    assert_eq!(of(&kept.id).turn, Some(1));
    assert_eq!(row(&c, &left), (None, vec![card.clone()]));
    // A rebuild says the same, and a second time changes nothing.
    c.core.build(Some(true));
    c.core.settled().await;
    assert_eq!(row(&c, &left), (None, vec![card.clone()]));
    assert_eq!(row(&c, &kept), (Some(1), vec![card, of_turn(1)]));
    assert!(
        notes::unlink_turns(&notes_file(&c), ID, &turns)
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn redo_links_the_note_again_and_the_chat_is_read_again() {
    for store in [mem, sqlite] {
        let c = chat(&["alphaone", "bravotwo", "charliethree"], store).await;
        let note = note_on(&c, 3, "Retry three times");
        c.core.build(None);
        c.core.settled().await;
        let before = (row(&c, &note), journal(c.dir.path()));
        let taken = c.back(3).await;
        let unlinked = notes::unlink_turns(&notes_file(&c), ID, &numbers(&taken)).unwrap();
        assert!(!c.turn(3));
        // Redo: the file, the notes, then the core with the journal's lines.
        let dir = c.dir.path().to_path_buf();
        sessions(&dir).save(&session(&dir, &c.words)).unwrap();
        assert_eq!(notes::link_turns(&notes_file(&c), ID, &unlinked), Ok(1));
        c.core
            .brought_back(ID, move || {
                let mut lines = journal(&dir);
                lines.extend(taken);
                write_journal(&dir, &lines);
            })
            .await
            .unwrap();
        c.core.settled().await;
        assert!(c.turn(3) && c.call(3));
        assert!(c.find("charliethree").contains(&format!("turn:{ID}/3")));
        assert_eq!(c.store.made("src/f3.rs", 5).unwrap().chats.len(), 1);
        assert_eq!((row(&c, &note), journal(c.dir.path())), before);
        // The next turn is the fourth.
        let s = session(c.dir.path(), &c.words);
        c.core.turn_started(&s, None, "and another");
        assert_eq!(numbers(&journal(c.dir.path())), [1, 2, 3, 4]);
    }
}

#[tokio::test]
async fn a_rebuild_does_not_bring_back_the_calls_of_a_turn_that_left() {
    let c = chat(&["alphaone", "bravotwo", "charliethree"], mem).await;
    c.back(2).await;
    c.core.build(Some(true));
    c.core.settled().await;
    // The trace still has every call: it is the evidence of what ran.
    let trace = std::fs::read_to_string(c.dir.path().join(format!("traces/{ID}.jsonl"))).unwrap();
    assert_eq!(trace.lines().count(), 3);
    assert!(c.turn(1) && c.call(1));
    for n in [2, 3] {
        assert!(!c.turn(n) && !c.call(n), "turn {n} came back");
        let made = c.store.made(&format!("src/f{n}.rs"), 5);
        assert!(made.is_err() || made.unwrap().chats.is_empty());
    }
}

/// With `verify.trace` off each start of the engine counts from 1: turns 1, 2, then 1, 2 again.
/// The going-back is over the second 1 and 2.
#[tokio::test]
async fn a_chat_whose_numbers_repeat_is_read_again_and_loses_no_turn_that_stays() {
    let c = chat(&["alphaone", "bravotwo", "charliethree", "deltafour"], mem).await;
    let dir = c.dir.path();
    std::fs::remove_file(dir.join(format!("traces/{ID}.jsonl"))).unwrap();
    let lines: Vec<Line> = [(1, 0), (2, 2), (1, 4), (2, 6)]
        .into_iter()
        .flat_map(|(turn, message)| lines_of(turn, message))
        .collect();
    write_journal(dir, &lines);
    c.core.build(Some(true));
    c.core.settled().await;
    assert!(c.find("deltafour").contains(&format!("turn:{ID}/2")));
    let taken = c.back(3).await;
    assert_eq!(numbers(&taken), [1, 2]);
    c.core.settled().await;
    for (word, n) in [("alphaone", 1), ("bravotwo", 2)] {
        let found = c.find(word);
        assert!(found.contains(&format!("turn:{ID}/{n}")), "{word}: {found}");
    }
    for word in ["charliethree", "deltafour"] {
        assert!(!c.find(word).contains(ID), "{word} stayed");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_journal_line_appended_during_going_back_is_not_lost() {
    let c = chat(&["alphaone", "bravotwo", "charliethree"], mem).await;
    let dir = c.dir.path().to_path_buf();
    let (reading, read_it) = mpsc::channel();
    let core = c.core.clone();
    // Another of the core's writers, of a turn that stays, between the read and the rewrite.
    let writer = std::thread::spawn(move || {
        read_it.recv_timeout(Duration::from_secs(20)).unwrap();
        let args = json!({});
        let facts = CallFacts {
            metadata: &args,
            args: &args,
            server: Some("docs".into()),
        };
        core.call_with(&call(2), ID, facts);
    });
    let cut = {
        let dir = dir.clone();
        move || {
            let lines = journal(&dir);
            reading.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(200));
            write_journal(&dir, &lines[..4]);
            numbers(&lines[4..])
        }
    };
    c.core.went_back(ID, 4, cut).await.unwrap();
    tokio::task::spawn_blocking(move || writer.join().unwrap())
        .await
        .unwrap();
    let now = journal(&dir);
    assert_eq!(numbers(&now), [1, 2]);
    assert!(
        (now.iter()).any(|l| matches!(l, Line::Used { server, .. } if server == "docs")),
        "{now:?}"
    );
}

/// Answers when told to, and cannot be aborted while it waits.
struct Slow {
    asked: mpsc::Sender<()>,
    answer: Mutex<mpsc::Receiver<&'static str>>,
}

impl ModelTier for Slow {
    fn complete(
        &self,
        _: &str,
        _: &str,
        _: u32,
    ) -> futures::future::BoxFuture<'_, Result<String, String>> {
        Box::pin(async move {
            self.asked.send(()).unwrap();
            let label = (self.answer.lock().unwrap())
                .recv_timeout(Duration::from_secs(20))
                .unwrap();
            Ok(
                json!({"decisions": [{"label": label, "text": label, "evidence": ["turn"]}]})
                    .to_string(),
            )
        })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tier_result_for_a_turn_that_left_is_dropped() {
    let c = chat(&["alphaone", "bravotwo"], mem).await;
    let (asked, was_asked) = mpsc::channel();
    let (tell, answer) = mpsc::channel();
    let slow = Slow {
        asked,
        answer: Mutex::new(answer),
    };
    let dir = c.dir.path();
    let core = core_on(dir, c.store.clone(), Some(Arc::new(slow))).with_gate(|_, _, _| true);
    let c = Chat { core, ..c };
    let dir = c.dir.path();
    let s = session(dir, &["alphaone", "bravotwo"]);
    let turn = |word: &str| {
        c.core
            .turn_started(&s, Some(3), &format!("please {word} it"));
        c.core.turn_finished("completed", "done", true);
        was_asked.recv_timeout(Duration::from_secs(20)).unwrap();
    };
    turn("charliethree");
    c.back(3).await;
    // The answer comes after the turn left; the next turn takes its number.
    tell.send("the left decision").unwrap();
    turn("deltafour");
    tell.send("the kept decision").unwrap();
    for _ in 0..500 {
        c.core.settled().await;
        if c.live("decision:the-kept-decision") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(c.live("decision:the-kept-decision"), "the pass works");
    assert!(
        c.store
            .node("decision:the-left-decision")
            .unwrap()
            .is_none(),
        "a decision of a turn that left"
    );
}

#[tokio::test]
async fn after_the_next_message_the_store_file_holds_no_word_of_the_turns_that_left() {
    let c = chat(&["alphaone", "bravotwo", "charliethree"], sqlite).await;
    let holding = |word: &str| -> Vec<PathBuf> {
        let store = c.store.path().unwrap();
        (["", "-wal"].iter())
            .map(|end| PathBuf::from(format!("{}{end}", store.display())))
            .filter(|f| {
                let bytes = std::fs::read(f).unwrap_or_default();
                bytes.windows(word.len()).any(|w| w == word.as_bytes())
            })
            .collect()
    };
    assert!(!holding("charliethree").is_empty());
    c.back(2).await;
    // What `settle` does as the next message starts its turn.
    c.core.scrub();
    let s = session(c.dir.path(), &["alphaone"]);
    c.core.turn_started(&s, Some(2), "please deltafour it");
    c.core.settled().await;
    for word in ["bravotwo", "charliethree", "ravotwo", "harliethree"] {
        assert_eq!(holding(word), Vec::<PathBuf>::new(), "{word}");
    }
    assert!(!holding("alphaone").is_empty() && !holding("deltafour").is_empty());
}

/// Beyond the design's names: with a title made of its first prompt, a chat's row holds more of
/// that prompt than the title does.
#[tokio::test]
async fn an_emptied_chat_keeps_its_title_and_none_of_its_first_prompt() {
    let c = chat(&["alphaone", "bravotwo"], mem).await;
    let prompt = "please make the export of the monthly billing report echofive";
    let title: String = prompt.chars().take(50).collect();
    let mut s = session(c.dir.path(), &[]);
    s.title = Some(title.clone());
    c.core.turn_started(&s, Some(1), prompt);
    c.core.settled().await;
    let label = || {
        let row = c.store.node(&format!("ses:{ID}")).unwrap().unwrap();
        assert!(row.live());
        row.label
    };
    assert_eq!(label(), prompt);
    sessions(c.dir.path()).save(&s).unwrap();
    let dir = c.dir.path().to_path_buf();
    c.core
        .went_back(ID, 0, move || numbers(&take_from(&dir, 0)))
        .await
        .unwrap();
    assert_eq!(label(), title.trim_end());
    assert!(!c.turn(1) && !c.turn(2) && !c.find("echofive").contains(ID));
}

#[tokio::test]
async fn a_team_record_built_after_going_back_names_nothing_that_left() {
    let c = chat(&["alphaone", "bravotwo", "charliethree"], mem).await;
    let ident = hae_knowledge::extract::git::Identity {
        repository: "repo:github.com/acme/billing".into(),
        label: "acme/billing".into(),
        remote: Some("github.com/acme/billing".into()),
        branch: Some("main".into()),
        head: None,
        default_branch: Some("main".into()),
        base: None,
    };
    let batch = hae_knowledge::extract::git::identity_batch(&ident, Some(ID), 100);
    c.store.apply(batch, 100).unwrap();
    for n in [2u32, 3] {
        let made = Observation::Head {
            session: ID.into(),
            turn: n,
            made: vec![format!("{n:040}")],
            at: 100,
        };
        c.store.apply(observe(&made, &[]), 100).unwrap();
    }
    let scope = hae_team::Scope {
        organizations: vec!["github.com/acme".into()],
        repositories: vec![],
    };
    let input = hae_team::PacketInput {
        session: ID,
        team_hash: "0123456789abcdef",
        author: "acct:github.com/alice",
        key_fingerprint: "SHA256:alice",
        level: hae_team::packet::Level::Notes,
        redact: &[],
        redact_labels: &[],
        secrets: &[],
        vocabulary: None,
        scope: &scope,
        ended: None,
        now: 300,
    };
    let record = || {
        let packet = hae_team::packet::build(&*c.store, &input).unwrap();
        hae_team::packet::view(&packet)
    };
    let third = format!("{:040}", 3);
    let before = record();
    assert!(before.contains("src/f3.rs") && before.contains(&third));
    c.back(3).await;
    let after = record();
    for gone in ["src/f3.rs", third.as_str(), "charliethree"] {
        assert!(!after.contains(gone), "{gone} in {after}");
    }
    assert!(after.contains("src/f2.rs") && after.contains(&format!("{:040}", 2)));
}
