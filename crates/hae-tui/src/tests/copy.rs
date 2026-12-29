//! 0.3.2 CB2 (docs/design/V0.3.2-PART-B.md §3.3): `/copy` in the terminal. No test sets
//! `AppState.pbcopy`, so none touches the clipboard of the machine it runs on.

use base64::Engine as _;

use super::*;
use crate::attach::Panel;

fn said(s: &mut AppState, text: &str) {
    s.apply(&AgentEvent::TurnStarted);
    s.apply(&AgentEvent::TextDelta { text: text.into() });
    s.apply(&AgentEvent::TurnFinished {
        reason: TurnEnd::Completed,
    });
}

fn asked(s: &mut AppState, question: &str, answer: &str) {
    send(s, question);
    said(s, answer);
}

fn send(s: &mut AppState, line: &str) {
    typed(s, line);
    s.handle_key(key(KeyCode::Esc)); // the palette
    if s.input.lines().join("").is_empty() {
        typed(s, line);
    }
    s.handle_key(key(KeyCode::Enter));
}

/// What `/copy …` sent to the terminal, decoded, and what it said.
fn copied(s: &mut AppState, line: &str) -> (Option<String>, String) {
    send(s, line);
    let sent = s.to_terminal.take().map(|sequence| {
        let data = sequence.strip_prefix("\x1b]52;c;").unwrap();
        let data = data.strip_suffix('\x07').unwrap();
        let bytes = base64::engine::general_purpose::STANDARD.decode(data);
        String::from_utf8(bytes.unwrap()).unwrap()
    });
    let words = match &s.entries.last().unwrap().block {
        Block::Panel(Panel::Copied(text)) => text.clone(),
        Block::Notice { text, error: true } => text.clone(),
        _ => panic!("no reply"),
    };
    (sent, words)
}

const FIRST: &str = "The **first** answer.\n";

fn chat() -> AppState {
    let mut s = state();
    asked(&mut s, "one", FIRST);
    // what it says between its steps is no answer
    send(&mut s, "two");
    s.apply(&AgentEvent::TurnStarted);
    s.apply(&AgentEvent::TextDelta {
        text: "I look first.".into(),
    });
    s.apply(&AgentEvent::ReasoningDelta { text: "hm".into() });
    s.apply(&AgentEvent::TextDelta {
        text: "Run:\n\n```sh\ncargo a\n```\n\n- or\n\n  ```sh\n  cargo b\n  cargo c\n  ```\n"
            .into(),
    });
    s.apply(&AgentEvent::TurnFinished {
        reason: TurnEnd::Completed,
    });
    s
}

#[test]
fn copy_writes_one_osc_52_with_the_answers_source() {
    let mut s = chat();
    let (sent, words) = copied(&mut s, "/copy 2");
    assert_eq!(sent.as_deref(), Some(FIRST));
    assert_eq!(
        words,
        "copied answer 2 from the end (22 characters); sent to your terminal, which does not say \
         whether it took it: if it does not paste, use /export"
    );
    let (sent, words) = copied(&mut s, "/copy");
    assert!(sent.unwrap().starts_with("Run:\n\n```sh"));
    assert!(words.starts_with("copied the last answer ("), "{words}");
    let (sent, words) = copied(&mut s, "/copy code");
    assert_eq!(sent.as_deref(), Some("cargo b\ncargo c"));
    assert!(words.starts_with("copied the last code block of the last answer (15 "));
    let screen = text(&mut s);
    assert!(screen.contains("✓ copy"), "{screen}");
}

#[test]
fn copy_says_why_there_is_nothing_to_copy() {
    let mut s = state();
    let nothing = |s: &mut AppState, line: &str| {
        let (sent, words) = copied(s, line);
        assert_eq!(sent, None, "{line}");
        words
    };
    assert_eq!(nothing(&mut s, "/copy"), "there is no answer to copy yet");
    asked(&mut s, "one", FIRST);
    assert_eq!(nothing(&mut s, "/copy 2"), "this chat has 1 answer");
    assert_eq!(
        nothing(&mut s, "/copy code"),
        "the last answer has no code block"
    );
    for wrong in ["/copy 0", "/copy it", "/copy -1"] {
        assert_eq!(nothing(&mut s, wrong), "usage: /copy [<n> | code]");
    }
}

#[test]
fn copy_while_a_turn_runs_takes_the_last_finished_answer() {
    let mut s = state();
    asked(&mut s, "one", FIRST);
    send(&mut s, "two");
    s.apply(&AgentEvent::TurnStarted);
    s.apply(&AgentEvent::TextDelta {
        text: "Half an ans".into(),
    });
    assert_eq!(copied(&mut s, "/copy").0.as_deref(), Some(FIRST));
}

#[test]
fn copy_strips_control_characters_and_bidi_marks_and_counts_them() {
    let mut s = state();
    asked(
        &mut s,
        "one",
        "a\u{1b}]52;c;eA==\u{7}b\n\tc\u{202e}d\u{2066}\u{200f}\u{61c}\u{9b}é",
    );
    let (sent, words) = copied(&mut s, "/copy");
    assert_eq!(sent.as_deref(), Some("a]52;c;eA==b\n\tcdé"));
    assert!(
        words.starts_with("copied the last answer (17 characters); 7 control characters removed;"),
        "{words}"
    );
}

#[test]
fn copy_over_the_limit_is_refused_with_the_size() {
    // 55,500 bytes are 74,000 of base64
    let mut s = state();
    asked(&mut s, "one", &"x".repeat(55_500));
    assert_eq!(copied(&mut s, "/copy").0.map(|t| t.len()), Some(55_500));
    asked(&mut s, "two", &"x".repeat(55_501));
    assert_eq!(
        copied(&mut s, "/copy"),
        (
            None,
            "too long to copy through the terminal (55,501 characters): use /export".into()
        )
    );
}
