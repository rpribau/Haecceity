//! Prompt submission while a turn is running.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use hae_config::TuiConfig;
use hae_protocol::{AgentEvent, Op, TurnEnd};
use hae_tui::AppState;

fn type_text(state: &mut AppState, text: &str) {
    for c in text.chars() {
        assert_eq!(
            state.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)),
            None
        );
    }
}

fn enter(state: &mut AppState) -> Option<Op> {
    state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
}

#[test]
fn enter_when_idle_sends_the_prompt() {
    let mut state = AppState::new(TuiConfig::default());
    type_text(&mut state, "hello");
    assert_eq!(
        enter(&mut state),
        Some(Op::UserInput {
            text: "hello".into(),
            attachments: Vec::new()
        })
    );
}

/// Enter during a busy turn sends the prompt: the engine already queues `UserInput` ops that
/// arrive mid-turn (T1-014).
#[test]
fn enter_during_a_turn_queues_the_prompt() {
    let mut state = AppState::new(TuiConfig::default());
    state.apply(&AgentEvent::TurnStarted);
    type_text(&mut state, "and also this");
    assert_eq!(
        enter(&mut state),
        Some(Op::UserInput {
            text: "and also this".into(),
            attachments: Vec::new()
        })
    );
}

/// Text typed during a turn but not submitted stays in the editor until the turn ends.
#[test]
fn text_typed_during_a_turn_survives_until_it_ends() {
    let mut state = AppState::new(TuiConfig::default());
    state.apply(&AgentEvent::TurnStarted);
    type_text(&mut state, "later");
    state.apply(&AgentEvent::TurnFinished {
        reason: TurnEnd::Completed,
    });
    assert_eq!(
        enter(&mut state),
        Some(Op::UserInput {
            text: "later".into(),
            attachments: Vec::new()
        })
    );
}

fn screen(state: &mut AppState) -> String {
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(60, 30)).unwrap();
    terminal.draw(|f| state.render(f)).unwrap();
    let buffer = terminal.backend().buffer();
    (0..buffer.area.height)
        .map(|y| {
            (0..buffer.area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn text(t: &str) -> AgentEvent {
    AgentEvent::TextDelta { text: t.into() }
}

/// T3-005: a prompt queued mid-turn is drawn at once, so the rest of the running answer appears
/// under it, and the queued turn's answer is appended to that same block.
#[test]
fn queued_prompt_does_not_split_or_merge_answers() {
    let mut state = AppState::new(TuiConfig::default());
    state.apply(&AgentEvent::TurnStarted);
    state.apply(&text("alpha-one "));
    type_text(&mut state, "bravo");
    assert!(enter(&mut state).is_some());
    state.apply(&text("alpha-two"));
    state.apply(&AgentEvent::TurnFinished {
        reason: TurnEnd::Completed,
    });
    state.apply(&AgentEvent::TurnStarted);
    state.apply(&text("charlie"));
    state.apply(&AgentEvent::TurnFinished {
        reason: TurnEnd::Completed,
    });
    let screen = screen(&mut state);
    let at = |s: &str| {
        screen
            .find(s)
            .unwrap_or_else(|| panic!("{s} missing:\n{screen}"))
    };
    assert!(at("alpha-two") < at("bravo"), "{screen}");
    assert!(!screen.contains("alpha-twocharlie"), "{screen}");
    assert!(at("bravo") < at("charlie"), "{screen}");
}

/// TD2: a request is its turn's heading at the margin, so `"  bravo "` finds its line (an answer
/// `bravo-answer` does not match it).
fn pos(screen: &str, s: &str) -> usize {
    screen
        .find(s)
        .unwrap_or_else(|| panic!("{s} missing:\n{screen}"))
}

/// T3-005: a queued prompt is marked "queued" and joins the transcript only when its turn starts.
#[test]
fn queued_prompt_is_marked_queued_until_its_turn_starts() {
    let mut state = AppState::new(TuiConfig::default());
    state.apply(&AgentEvent::TurnStarted);
    state.apply(&text("alpha"));
    type_text(&mut state, "bravo");
    assert!(enter(&mut state).is_some());
    let waiting = screen(&mut state);
    assert!(
        pos(&waiting, "  bravo ") < pos(&waiting, "queued"),
        "{waiting}"
    );
    assert!(
        pos(&waiting, "alpha") < pos(&waiting, "  bravo "),
        "{waiting}"
    );
    state.apply(&AgentEvent::TurnFinished {
        reason: TurnEnd::Completed,
    });
    assert!(screen(&mut state).contains("queued"));
    state.apply(&AgentEvent::TurnStarted);
    let started = screen(&mut state);
    assert!(!started.contains("queued"), "{started}");
    assert!(
        pos(&started, "alpha") < pos(&started, "  bravo "),
        "{started}"
    );
}

/// T3-005: several queued prompts enter the transcript in send order, each after the answer before it.
#[test]
fn queued_prompts_keep_their_send_order() {
    let mut state = AppState::new(TuiConfig::default());
    state.apply(&AgentEvent::TurnStarted);
    state.apply(&text("alpha"));
    for prompt in ["bravo", "charlie"] {
        type_text(&mut state, prompt);
        assert!(enter(&mut state).is_some());
    }
    for answer in ["bravo-answer", "charlie-answer"] {
        state.apply(&AgentEvent::TurnFinished {
            reason: TurnEnd::Completed,
        });
        state.apply(&AgentEvent::TurnStarted);
        state.apply(&text(answer));
    }
    state.apply(&AgentEvent::TurnFinished {
        reason: TurnEnd::Completed,
    });
    let shown = screen(&mut state);
    assert!(!shown.contains("queued"), "{shown}");
    assert!(pos(&shown, "alpha") < pos(&shown, "  bravo "), "{shown}");
    assert!(
        pos(&shown, "  bravo ") < pos(&shown, "bravo-answer"),
        "{shown}"
    );
    assert!(
        pos(&shown, "bravo-answer") < pos(&shown, "  charlie "),
        "{shown}"
    );
    assert!(
        pos(&shown, "  charlie ") < pos(&shown, "charlie-answer"),
        "{shown}"
    );
}

/// T3-005: a prompt sent while an earlier idle prompt has not started yet waits behind it.
#[test]
fn prompt_sent_before_an_idle_prompt_starts_waits_behind_it() {
    let mut state = AppState::new(TuiConfig::default());
    type_text(&mut state, "one");
    assert!(enter(&mut state).is_some());
    type_text(&mut state, "two");
    assert!(enter(&mut state).is_some());
    let waiting = screen(&mut state);
    assert_eq!(waiting.matches("queued").count(), 1, "{waiting}");
    state.apply(&AgentEvent::TurnStarted);
    state.apply(&text("one-answer"));
    state.apply(&AgentEvent::TurnFinished {
        reason: TurnEnd::Completed,
    });
    state.apply(&AgentEvent::TurnStarted);
    state.apply(&text("two-answer"));
    state.apply(&AgentEvent::TurnFinished {
        reason: TurnEnd::Completed,
    });
    let shown = screen(&mut state);
    assert!(!shown.contains("queued"), "{shown}");
    assert!(pos(&shown, "  one ") < pos(&shown, "one-answer"), "{shown}");
    assert!(pos(&shown, "one-answer") < pos(&shown, "  two "), "{shown}");
    assert!(pos(&shown, "  two ") < pos(&shown, "two-answer"), "{shown}");
}

/// T3-005: interrupting the running turn leaves the queued prompt for the turn after it.
#[test]
fn interrupt_keeps_a_queued_prompt_for_its_own_turn() {
    let mut state = AppState::new(TuiConfig::default());
    state.apply(&AgentEvent::TurnStarted);
    state.apply(&text("alpha"));
    type_text(&mut state, "bravo");
    assert!(enter(&mut state).is_some());
    assert_eq!(
        state.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
        Some(Op::Interrupt)
    );
    state.apply(&AgentEvent::TurnFinished {
        reason: TurnEnd::Interrupted,
    });
    assert!(screen(&mut state).contains("queued"));
    state.apply(&AgentEvent::TurnStarted);
    state.apply(&text("charlie"));
    state.apply(&AgentEvent::TurnFinished {
        reason: TurnEnd::Completed,
    });
    let shown = screen(&mut state);
    assert!(!shown.contains("queued"), "{shown}");
    assert!(pos(&shown, "alpha") < pos(&shown, "  bravo "), "{shown}");
    assert!(pos(&shown, "  bravo ") < pos(&shown, "charlie"), "{shown}");
}

/// T3-005: a slash command typed during a turn is not queued; it waits in the editor for the turn to end.
#[test]
fn slash_command_during_a_turn_is_not_queued() {
    let mut state = AppState::new(TuiConfig::default());
    state.apply(&AgentEvent::TurnStarted);
    type_text(&mut state, "/compact");
    assert_eq!(enter(&mut state), None);
    assert!(!screen(&mut state).contains("queued"));
    state.apply(&AgentEvent::TurnFinished {
        reason: TurnEnd::Completed,
    });
    assert_eq!(enter(&mut state), Some(Op::Compact));
}

/// T3-005: a command that starts no turn (unknown name) does not hold back the prompt after it.
#[test]
fn failed_command_does_not_hold_back_the_next_prompt() {
    let mut state = AppState::new(TuiConfig::default());
    type_text(&mut state, "/nope");
    assert_eq!(
        enter(&mut state),
        Some(Op::RunCommand {
            name: "nope".into(),
            arguments: String::new(),
            attachments: Vec::new()
        })
    );
    state.apply(&AgentEvent::Error {
        message: "unknown command /nope".into(),
    });
    type_text(&mut state, "hi");
    assert_eq!(
        enter(&mut state),
        Some(Op::UserInput {
            text: "hi".into(),
            attachments: Vec::new()
        })
    );
    let shown = screen(&mut state);
    assert!(!shown.contains("queued"), "{shown}");
    assert!(pos(&shown, "  /nope ") < pos(&shown, "  hi "), "{shown}");
}

// ---- TD3 (TUI-DESIGN §4.5), T103-001: the focus rule. An ask never takes the keys by itself: it waits
// unlit and Tab moves to it. A key typed for the composer never answers an ask.

fn ask(state: &mut AppState, id: &str) {
    state.apply(&AgentEvent::PermissionRequested {
        request: hae_protocol::PermissionRequest {
            id: id.into(),
            session_id: "ses_1".into(),
            tool_call_id: None,
            permission: "bash".into(),
            patterns: vec!["rm -rf target".into()],
            always: vec!["rm *".into()],
            metadata: serde_json::json!({ "command": "rm -rf target" }),
            child: None,
        },
    });
}

fn press(state: &mut AppState, code: KeyCode) -> Option<Op> {
    state.handle_key(KeyEvent::new(code, KeyModifiers::NONE))
}

fn answers(op: &Option<Op>) -> bool {
    matches!(op, Some(Op::PermissionReply { .. } | Op::SetMode { .. }))
}

/// Every key the asks use, typed into a composer that has text when the ask opens, lands in the
/// composer, through pauses of any length; Enter sends the message, never an answer.
#[test]
fn an_ask_that_opens_while_the_person_types_leaves_the_keys_in_the_composer() {
    let mut state = AppState::new(TuiConfig::default());
    state.apply(&AgentEvent::TurnStarted);
    type_text(&mut state, "then upd");
    ask(&mut state, "p1");
    screen(&mut state);
    for c in "ate o a r f 1 2 3 4 m e y w".chars() {
        screen(&mut state);
        let op = press(&mut state, KeyCode::Char(c));
        assert_eq!(op, None, "{c}");
    }
    // a pause as long as any wait
    std::thread::sleep(std::time::Duration::from_millis(800));
    screen(&mut state);
    for code in [
        KeyCode::Char('a'),
        KeyCode::Char('o'),
        KeyCode::Left,
        KeyCode::Right,
    ] {
        assert!(!answers(&press(&mut state, code)), "{code:?}");
    }
    let shown = screen(&mut state);
    assert!(
        shown.contains("▌ then update o a r f 1 2 3 4 m e y wao"),
        "{shown}"
    );
    assert_eq!(
        press(&mut state, KeyCode::Enter),
        Some(Op::UserInput {
            text: "then update o a r f 1 2 3 4 m e y wao".into(),
            attachments: Vec::new()
        })
    );
    // the ask still waits, unlit, and says how to reach it
    let shown = screen(&mut state);
    assert!(shown.contains("o run once"), "{shown}");
    assert!(shown.contains("tab"), "{shown}");
}

/// An emptied composer keeps the keys (only Tab moves them), and a paste never moves them or answers.
#[test]
fn an_emptied_composer_or_a_paste_does_not_hand_the_keys_to_the_ask() {
    let mut state = AppState::new(TuiConfig::default());
    state.apply(&AgentEvent::TurnStarted);
    type_text(&mut state, "x");
    ask(&mut state, "p1");
    screen(&mut state);
    assert_eq!(press(&mut state, KeyCode::Backspace), None);
    std::thread::sleep(std::time::Duration::from_millis(800));
    screen(&mut state);
    for c in "oar".chars() {
        assert!(!answers(&press(&mut state, KeyCode::Char(c))), "{c}");
    }
    state.handle_paste("o\na\n");
    assert!(!answers(&press(&mut state, KeyCode::Char('o'))));
    let shown = screen(&mut state);
    assert!(shown.contains("▌ oaro"), "{shown}");
}

/// Tab gives the keys to the ask: the approving keys then wait, as for any ask, and act; Tab again
/// gives them back with the composer's text intact. The next ask, on an empty composer, takes them.
#[test]
fn tab_moves_the_keys_between_the_composer_and_the_ask() {
    let mut state = AppState::new(TuiConfig::default());
    state.apply(&AgentEvent::TurnStarted);
    type_text(&mut state, "draft");
    ask(&mut state, "p1");
    ask(&mut state, "p2");
    screen(&mut state);
    assert_eq!(press(&mut state, KeyCode::Tab), None);
    screen(&mut state);
    // just after Tab nothing approves; reject would
    assert_eq!(press(&mut state, KeyCode::Char('o')), None);
    assert_eq!(press(&mut state, KeyCode::Tab), None);
    type_text(&mut state, " more");
    assert_eq!(press(&mut state, KeyCode::Tab), None);
    screen(&mut state);
    std::thread::sleep(std::time::Duration::from_millis(800));
    screen(&mut state);
    assert_eq!(
        press(&mut state, KeyCode::Char('o')),
        Some(Op::PermissionReply {
            request_id: "p1".into(),
            reply: hae_protocol::PermissionReply::Once
        })
    );
    // p2 came to the front with text in the composer: the composer has the keys again
    screen(&mut state);
    assert!(!answers(&press(&mut state, KeyCode::Char('r'))));
    let shown = screen(&mut state);
    assert!(shown.contains("▌ draft morer"), "{shown}");
}

/// An ask that opens on an empty composer has the keys (its key row in the composer's place); Tab
/// gives them to the composer, where letters are text.
#[test]
fn an_ask_on_an_empty_composer_has_the_keys_only_after_tab() {
    let mut state = AppState::new(TuiConfig::default());
    state.apply(&AgentEvent::TurnStarted);
    ask(&mut state, "p1");
    let shown = screen(&mut state);
    assert!(!shown.contains("▌ o run once"), "{shown}");
    assert_eq!(press(&mut state, KeyCode::Tab), None);
    let shown = screen(&mut state);
    assert!(shown.contains("▌ o run once"), "{shown}");
    assert_eq!(press(&mut state, KeyCode::Tab), None);
    type_text(&mut state, "oar");
    let shown = screen(&mut state);
    assert!(shown.contains("▌ oar"), "{shown}");
    assert!(!shown.contains("▌ o run once"), "{shown}");
}
