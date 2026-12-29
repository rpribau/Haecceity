//! Prompt submission while a turn is running.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use hae_config::TuiConfig;
use hae_protocol::commands::{CommandDef, Run};
use hae_protocol::{AgentEvent, Message, Op, TurnEnd, WentBack};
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

// ---- AT6: steer and the pasted path (docs/design/ATTACH-STEER-IMAGES.md §9.5, §5.2) ----

/// D14: Enter keeps queueing; Ctrl+S, Ctrl+Enter and `/steer` redirect the turn, and send with none.
#[test]
fn ctrl_s_steers_and_enter_still_queues() {
    let steer = |code| KeyEvent::new(code, KeyModifiers::CONTROL);
    let keys = [KeyCode::Char('s'), KeyCode::Enter];
    for code in keys {
        let mut state = AppState::new(TuiConfig::default());
        state.apply(&AgentEvent::TurnStarted);
        state.apply(&text("Working on it."));
        type_text(&mut state, "later");
        assert!(matches!(enter(&mut state), Some(Op::UserInput { .. })));
        assert_eq!(state.handle_key(steer(code)), None, "an empty editor");
        type_text(&mut state, "now");
        assert_eq!(
            state.handle_key(steer(code)),
            Some(Op::Steer {
                text: "now".into(),
                attachments: Vec::new()
            })
        );
        let shown = screen(&mut state);
        assert!(shown.contains("steer    now"), "{shown}");
        assert!(shown.contains("next     later"), "{shown}");
        // the engine took it: one mark, and what is queued still waits
        state.apply(&AgentEvent::Steered {
            text: "now".into(),
            cancelled: 1,
        });
        let shown = screen(&mut state);
        assert!(shown.contains("steered  now"), "{shown}");
        assert!(shown.contains("next     later"), "{shown}");
    }
    let mut state = AppState::new(TuiConfig::default());
    state.apply(&AgentEvent::TurnStarted);
    type_text(&mut state, "/steer now");
    assert!(matches!(enter(&mut state), Some(Op::Steer { text, .. }) if text == "now"));
    let mut state = AppState::new(TuiConfig::default());
    type_text(&mut state, "idle");
    assert!(matches!(
        state.handle_key(steer(KeyCode::Char('s'))),
        Some(Op::UserInput { .. })
    ));
}

/// No text a person types for the composer, and no paste, cuts the running work: only the keys and
/// the command do, with an ask open or not.
#[test]
fn text_typed_toward_the_composer_never_steers() {
    for with_ask in [false, true] {
        let mut state = AppState::new(TuiConfig::default());
        state.apply(&AgentEvent::TurnStarted);
        if with_ask {
            ask(&mut state, "p1");
            screen(&mut state);
        }
        type_text(&mut state, "sS steer ctrl+s now");
        state.handle_paste("\u{13}steer\r\n/steer now");
        let mods = [KeyModifiers::NONE, KeyModifiers::SHIFT, KeyModifiers::ALT];
        for (code, m) in ['s', 'S']
            .into_iter()
            .flat_map(|c| mods.map(|m| (KeyCode::Char(c), m)))
        {
            assert_eq!(state.handle_key(KeyEvent::new(code, m)), None);
        }
        let op = enter(&mut state);
        assert!(matches!(op, Some(Op::UserInput { .. })), "{op:?}");
    }
}

/// Dragging a file onto a terminal pastes its path.
#[test]
fn a_pasted_path_becomes_an_at_reference() {
    let dir = std::env::temp_dir().join(format!("hae-at6-paste-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("shots")).unwrap();
    std::fs::write(dir.join("shots/a.png"), "x").unwrap();
    let mut state = AppState::new(TuiConfig::default());
    state.set_subagents(Vec::new(), dir.clone());
    type_text(&mut state, "see ");
    state.handle_paste(&format!("{}\n", dir.join("shots/a.png").display()));
    state.handle_paste(&dir.join("shots").display().to_string());
    assert!(matches!(
        enter(&mut state),
        Some(Op::UserInput { text, attachments })
            if text == "see @shots/a.png @shots/" && attachments.is_empty()
    ));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// T119-003: what the engine answers beside a turn is sent during one; the rest still waits.
#[test]
fn a_command_the_engine_answers_beside_a_turn_is_sent_during_it() {
    let mut state = AppState::new(TuiConfig::default());
    state.set_builtins(vec![CommandDef {
        name: "team",
        run: Run::Engine,
        ..CommandDef::DEFAULT
    }]);
    state.apply(&AgentEvent::TurnStarted);
    for args in ["status", "snyc"] {
        type_text(&mut state, &format!("/team {args}"));
        assert_eq!(
            enter(&mut state),
            Some(Op::Command {
                name: "team".into(),
                args: args.into()
            })
        );
    }
    type_text(&mut state, "/team share");
    assert_eq!(enter(&mut state), None);
}

// ---- RW7: going back (docs/design/REWIND.md §18) ----

/// An idle chat of two turns whose engine goes back.
fn chat() -> AppState {
    let mut state = AppState::new(TuiConfig::default());
    state.set_builtins(
        ["rewind", "undo", "redo", "retry", "status"]
            .map(|name| CommandDef {
                name,
                run: Run::Engine,
                ..CommandDef::DEFAULT
            })
            .to_vec(),
    );
    state.restore(&[Message::user("First ask"), Message::user("Second ask")]);
    state
}

fn command(name: &str, args: &str) -> Option<Op> {
    Some(Op::Command {
        name: name.into(),
        args: args.into(),
    })
}

fn reply(state: &mut AppState, name: &str, data: serde_json::Value) {
    state.apply(&AgentEvent::CommandReply {
        name: name.into(),
        format: Default::default(),
        text: String::new(),
        is_error: false,
        data,
    });
}

/// Whether the row of `text` ends with the turn number `n`.
fn numbered(state: &mut AppState, text: &str, n: &str) -> bool {
    let screen = screen(state);
    let row = screen.lines().find(|l| l.contains(text));
    let row = row.unwrap_or_else(|| panic!("{text} missing:\n{screen}"));
    row.trim_end().ends_with(&format!(" {n}"))
}

#[test]
fn esc_esc_opens_the_list_only_when_idle() {
    let mut state = chat();
    assert_eq!(press(&mut state, KeyCode::Esc), None);
    assert!(screen(&mut state).contains("esc again: go back to an earlier message"));
    assert_eq!(press(&mut state, KeyCode::Esc), command("rewind", "--json"));
    // text in the editor: Esc is no gesture of the chat
    let mut state = chat();
    type_text(&mut state, "a thought");
    assert_eq!(press(&mut state, KeyCode::Esc), None);
    assert_eq!(press(&mut state, KeyCode::Esc), None);
    // an ask waits
    let mut state = chat();
    ask(&mut state, "a");
    screen(&mut state);
    for _ in 0..2 {
        assert!(!matches!(
            press(&mut state, KeyCode::Esc),
            Some(Op::Command { .. })
        ));
    }
    // an engine that cannot go back
    let mut state = AppState::new(TuiConfig::default());
    assert_eq!(press(&mut state, KeyCode::Esc), None);
    assert_eq!(press(&mut state, KeyCode::Esc), None);
}

#[test]
fn an_esc_that_stopped_a_turn_does_not_count() {
    let mut state = chat();
    state.apply(&AgentEvent::TurnStarted);
    assert_eq!(press(&mut state, KeyCode::Esc), Some(Op::Interrupt));
    assert_eq!(press(&mut state, KeyCode::Esc), Some(Op::Interrupt));
    state.apply(&AgentEvent::TurnFinished {
        reason: TurnEnd::Interrupted,
    });
    assert_eq!(press(&mut state, KeyCode::Esc), None, "the first of two");
    assert_eq!(press(&mut state, KeyCode::Esc), command("rewind", "--json"));
}

#[test]
fn enter_in_the_list_goes_back_and_fills_the_editor() {
    let mut state = chat();
    type_text(&mut state, "/rewind");
    assert_eq!(enter(&mut state), command("rewind", ""));
    let turn = |n: u32, prompt: &str| {
        serde_json::json!({"n": n, "message": n - 1, "is": format!("{n:08x}"), "prompt": prompt,
            "edits": 0, "commands": 0, "outside": 0, "kept": true})
    };
    reply(
        &mut state,
        "rewind",
        serde_json::json!({"turns": [turn(2, "Second ask"), turn(1, "First ask")],
            "redo": null, "interrupted": null, "store_bytes": 0}),
    );
    assert!(screen(&mut state).contains("Go back to before one of your messages"));
    assert_eq!(state.due_op(), command("rewind", "2 --json"));
    reply(
        &mut state,
        "rewind",
        serde_json::json!({"turn": turn(2, "Second ask"), "turns": 1, "back": [], "changed": [],
            "left": [], "more": [0, 0, 0], "commands": [], "commands_count": 0, "commits": [],
            "by_commands": {"paths": [], "count": 0, "cut": false, "watched": true},
            "outside": [], "children": 0, "running": false, "lost_attachments": 0, "force": ""}),
    );
    // Enter shows what will change; Enter again, not the same one held, goes back
    assert_eq!(enter(&mut state), None);
    assert!(screen(&mut state).contains("Go back to before turn 2: \"Second ask\""));
    std::thread::sleep(std::time::Duration::from_millis(350));
    assert_eq!(enter(&mut state), command("rewind", "2 --is 00000002"));
    let went: WentBack = serde_json::from_value(serde_json::json!({"turn": 2, "what": "all",
        "turns": 1, "back": 0, "redo": true,
        "editor": {"text": "Second ask", "attachments": []}}))
    .unwrap();
    state.apply(&AgentEvent::SessionLoaded {
        session_id: "ses_1".into(),
        title: None,
        messages: vec![Message::user("First ask")],
        went_back: Some(went.clone()),
    });
    reply(
        &mut state,
        "rewind",
        serde_json::json!({ "went_back": went }),
    );
    let shown = screen(&mut state);
    assert!(shown.contains("▌ Second ask"), "{shown}");
    assert!(shown.contains("Went back to before turn 2."), "{shown}");
    assert!(!shown.contains("Go back to before"), "{shown}");
}

#[test]
fn a_typed_command_is_not_a_turn() {
    let mut state = chat();
    type_text(&mut state, "/status");
    assert_eq!(enter(&mut state), command("status", ""));
    type_text(&mut state, "Third ask");
    enter(&mut state);
    assert!(!numbered(&mut state, "/status", "3"));
    assert!(numbered(&mut state, "Third ask", "3"));
}

#[test]
fn ctrl_u_still_undoes_typing() {
    let mut state = chat();
    type_text(&mut state, "ab");
    let ctrl_u = KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL);
    assert_eq!(state.handle_key(ctrl_u), None);
    let shown = screen(&mut state);
    assert!(shown.contains("▌ a "), "{shown}");
    assert!(!shown.contains("▌ ab"), "{shown}");
}

#[test]
fn a_stored_reminder_or_steer_is_not_a_turn() {
    let mut state = AppState::new(TuiConfig::default());
    let steer: Message = serde_json::from_value(serde_json::json!({"role": "user", "steer": true,
        "content": "<system-reminder>The person interrupted.</system-reminder>\n\nNot that one"}))
    .unwrap();
    state.restore(&[
        Message::user("First ask"),
        Message::user("<system-reminder>A hook's words.</system-reminder>"),
        steer,
        Message::user("Second ask"),
    ]);
    assert!(numbered(&mut state, "Second ask", "2"));
    let shown = screen(&mut state);
    assert!(shown.contains("Not that one"), "{shown}");
    assert!(!shown.contains("A hook's words"), "{shown}");
}
