//! Second re-test of the T3-005 fix (docs/bugs/T5-summary.md): queued prompts after turns that
//! do not complete normally.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use hae_config::TuiConfig;
use hae_protocol::{AgentEvent, TurnEnd};
use hae_tui::AppState;

fn send(state: &mut AppState, text: &str) {
    for c in text.chars() {
        state.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
    assert!(
        state
            .handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .is_some()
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

fn pos(screen: &str, s: &str) -> usize {
    screen
        .find(s)
        .unwrap_or_else(|| panic!("{s} missing:\n{screen}"))
}

/// T3-005: a running turn that fails or hits max steps still hands the screen to the queued
/// prompt in order, and the next answer is not glued to the failed one.
#[test]
fn queued_prompt_after_a_failed_or_capped_turn_keeps_its_place() {
    for end in [
        TurnEnd::Failed {
            message: "boom".into(),
        },
        TurnEnd::MaxSteps,
    ] {
        let mut state = AppState::new(TuiConfig::default());
        state.apply(&AgentEvent::TurnStarted);
        state.apply(&AgentEvent::TextDelta {
            text: "alpha".into(),
        });
        send(&mut state, "bravo");
        state.apply(&AgentEvent::TurnFinished { reason: end });
        assert!(screen(&mut state).contains("queued"));
        state.apply(&AgentEvent::TurnStarted);
        state.apply(&AgentEvent::TextDelta {
            text: "charlie".into(),
        });
        let s = screen(&mut state);
        assert!(!s.contains("queued"), "{s}");
        assert!(!s.contains("alphacharlie"), "{s}");
        assert!(pos(&s, "alpha") < pos(&s, "  bravo "), "{s}");
        assert!(pos(&s, "  bravo ") < pos(&s, "charlie"), "{s}");
    }
}
