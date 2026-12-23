//! CHATS-IN-ONTOLOGY.md §3.4 `[A2]`, audit finding 2 (a 0.3.0 bug, fixed in CH1): the backfill
//! counted every user message of a session file as a turn, so after an engine reminder, the
//! text after a compaction or a turn-end hook's text its turn numbers drifted from the trace's
//! (and so from the live rows). And §10.2: a store migrated to format 5 reads each chat again,
//! once, which also puts the rows of such a chat right. Temp dirs only; no model.

use std::sync::Arc;

use hae_core::knowledge::{KnowledgeCore, Options, session_observations, turn_starts};
use hae_core::{Session, SessionStore};
use hae_knowledge::*;
use hae_protocol::Message;

/// `crates/hae-core/src/compaction.rs::CONTINUE_PROMPT`, the text after an automatic compaction.
const CONTINUE: &str = "Continue if you have next steps, or stop and ask for clarification if you are unsure how to proceed.";

fn user(text: &str) -> Message {
    Message::User {
        content: text.into(),
    }
}

fn assistant(text: &str) -> Message {
    Message::Assistant {
        content: Some(text.into()),
        reasoning: None,
        tool_calls: Vec::new(),
    }
}

/// Two turns, and between them every kind of user message that is not one.
fn chat(id: &str, project: &std::path::Path) -> Session {
    Session {
        id: id.into(),
        agent: "build".into(),
        model: "m".into(),
        project: Some(project.to_path_buf()),
        created_at: 100,
        updated_at: 100,
        messages: vec![
            user("fix the export timeout\n\n<project_knowledge>\nhint\n</project_knowledge>"),
            assistant("working on it"),
            user(
                "<system-reminder>\nYour reply was cut off at the output limit.\n</system-reminder>",
            ),
            assistant("retry three times"),
            user(CONTINUE),
            assistant("still the first turn"),
            user("<system-reminder>\nHook check: tests fail\n</system-reminder>"),
            assistant("first answer"),
            user("now add a test"),
            assistant("second answer"),
        ],
        ..Session::default()
    }
}

#[test]
fn reminders_compactions_and_hook_texts_are_not_turns() {
    let project = tempfile::tempdir().unwrap();
    let s = chat("ses_a2", project.path());
    assert_eq!(turn_starts(&s), [0, 8]);
    let os = session_observations(&s, &[], project.path(), &|_| true);
    let turns: Vec<(u32, String)> = os
        .iter()
        .filter_map(|o| match o {
            Observation::TurnStarted { turn, prompt, .. } => Some((*turn, prompt.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(
        turns,
        [
            (1, "fix the export timeout".to_owned()),
            (2, "now add a test".to_owned())
        ]
    );
    // A turn's final answer is the last assistant text before the next turn starts.
    let answers: Vec<(u32, String)> = os
        .iter()
        .filter_map(|o| match o {
            Observation::TurnFinished { turn, answer, .. } => Some((*turn, answer.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(
        answers,
        [
            (1, "first answer".to_owned()),
            (2, "second answer".to_owned())
        ]
    );
}

/// A store as 0.3.0 left it (five turn rows for this two-turn chat, its counts, migrated to
/// format 5 so its mark is -1): the next build reads the chat again, the drifted rows go, the
/// mark becomes "read", and the build after it reads nothing.
#[tokio::test]
async fn a_migrated_store_reads_each_chat_again_and_drops_drifted_turns() {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    let sessions = SessionStore {
        dir: tmp.path().join("sessions"),
    };
    sessions.save(&chat("ses_a2", &project)).unwrap();
    let store = Arc::new(MemStore::new());
    for n in 1..=5 {
        let o = Observation::TurnStarted {
            session: "ses_a2".into(),
            turn: n,
            prompt: format!("0.3.0 turn {n}"),
            at: 100,
        };
        store.apply(observe(&o, &[]), 100).unwrap();
    }
    store.mark_session("ses_a2", 5, 0, 100).unwrap();
    assert_eq!(store.session_form("ses_a2").unwrap(), Some(form::UNREAD));
    let options = Options {
        config: hae_config::KnowledgeConfig::default(),
        project_root: project.clone(),
        data_dir: Some(tmp.path().to_path_buf()),
        sessions: Some(sessions),
        secrets: Vec::new(),
    };
    let (events, _rx) = tokio::sync::mpsc::channel(64);
    let core = KnowledgeCore::new(store.clone(), options, events, None);
    core.build(None);
    core.settled().await;
    let live = |key: &str| store.node(key).unwrap().is_some_and(|n| n.live());
    assert!(live("turn:ses_a2/1") && live("turn:ses_a2/2"));
    for n in 3..=5 {
        assert!(
            !live(&format!("turn:ses_a2/{n}")),
            "turn {n} drifted and is gone"
        );
    }
    let second = store.node("turn:ses_a2/2").unwrap().unwrap();
    assert_eq!(
        second.label, "now add a test",
        "turn 2 is the second prompt again"
    );
    assert_eq!(store.session_seen("ses_a2").unwrap(), Some((2, 0)));
    // CH2: the newest chat (of the default 200) is read in the long form.
    assert_eq!(store.session_form("ses_a2").unwrap(), Some(form::LONG));
    // Read: the next build leaves it alone.
    let before = store.node("turn:ses_a2/2").unwrap().unwrap().observed_at;
    core.build(None);
    core.settled().await;
    assert_eq!(
        store.node("turn:ses_a2/2").unwrap().unwrap().observed_at,
        before
    );
}
