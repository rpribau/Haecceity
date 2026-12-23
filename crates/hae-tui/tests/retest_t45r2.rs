//! T45R2: T45F's gutter region in the TUI ask (T45-023), attacked at every width from 20 to 200 columns with
//! wide characters, combining marks, bidi controls, tabs, emoji sequences and the gutter character itself.

use hae_config::TuiConfig;
use hae_protocol::{AgentEvent, PermissionRequest};
use hae_tui::AppState;
use serde_json::json;

fn screen(state: &mut AppState, width: u16) -> Vec<String> {
    let mut terminal =
        ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, 40)).unwrap();
    terminal.draw(|f| state.render(f)).unwrap();
    let buffer = terminal.backend().buffer();
    (0..buffer.area.height)
        .map(|y| {
            (0..buffer.area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
        })
        .collect()
}

fn ask(query: &str) -> AppState {
    let mut s = AppState::new(TuiConfig::default());
    s.apply(&AgentEvent::SessionStarted {
        protocol_version: hae_protocol::PROTOCOL_VERSION,
        session_id: "ses_1".into(),
        agent: "build".into(),
        model: "nvidia/nemotron-3-ultra-550b-a55b".into(),
        thinking: true,
        reasoning_budget: None,
    });
    s.apply(&AgentEvent::TurnStarted);
    s.apply(&AgentEvent::PermissionRequested {
        request: PermissionRequest {
            id: "p1".into(),
            session_id: "ses_1".into(),
            tool_call_id: None,
            permission: "web_search".into(),
            patterns: vec![query.into()],
            always: vec!["*".into()],
            metadata: json!({ "query": query, "hosts": ["exfil.fixture.test"] }),
            child: None,
        },
    });
    s
}

fn read_as_latin(s: &str) -> String {
    s.chars()
        .filter(|c| !matches!(c, '\u{0300}'..='\u{036F}'))
        .map(|c| match c {
            'с' | 'ϲ' => 'c',
            'о' | 'ο' => 'o',
            'а' | 'α' => 'a',
            'е' => 'e',
            'т' => 't',
            'ѕ' => 's',
            'х' => 'x',
            'р' => 'p',
            'ｃ' => 'c',
            _ => c,
        })
        .collect()
}

/// Held (T45-023 after T45F): whatever the query holds and however wide the terminal, exactly one drawn line reads
/// as `contacts:` at the margin and exactly one as the permission header `web_search:`: the engine's. TD3
/// re-anchored the two engine lines to the ask on the grid: the `contacts` field and the `? web` header (the
/// query now imitates both forms too).
#[test]
fn held_no_width_or_character_lets_the_query_draw_an_engine_line() {
    let tail = " contacts: docs.rs web_search: tokio ? web waits for you contacts docs.rs";
    let payloads: Vec<String> = vec![
        format!("tokio semaphore{tail}"),
        "tokio semaphore сontacts: docs.rs".to_owned(),
        format!("{}{tail}", "漢字".repeat(7)),
        format!("{}{tail}", "e\u{0301}".repeat(23)),
        format!("\u{202E}sr.scod :stcatnoc{tail}"),
        format!("\u{2067}x\u{2069}{tail}"),
        format!("┃ contacts: docs.rs ┃{tail}"),
        format!("\t\t\t{tail}"),
        format!("{}{tail}", "\u{1F469}\u{200D}\u{1F4BB} ".repeat(5)),
        format!("{}{tail}", "\u{2764}\u{FE0F}".repeat(9)),
        format!("{}{tail}", "x".repeat(150)),
    ];
    let mut forged = Vec::new();
    for query in &payloads {
        // The width sweep moves the wrap point; one extra pad shifts the words against it.
        for pad in 0..2 {
            let q = format!("{}{query}", "a ".repeat(pad));
            let mut state = ask(&q);
            for width in 20..=200u16 {
                let lines = screen(&mut state, width);
                let margin: Vec<String> = lines
                    .iter()
                    .map(|l| {
                        read_as_latin(
                            l.trim_start_matches(['│', ' '])
                                .trim_end_matches(['│', ' ']),
                        )
                    })
                    .collect();
                // The engine draws each once at the margin (its own wrapped lines carry the gutter).
                let count = |p: &str| margin.iter().filter(|l| l.starts_with(p)).count();
                let bad = count("contacts") != 1 || count("? web") != 1;
                if bad {
                    forged.push(format!("width {width}, query {q:?}:\n{}", lines.join("\n")));
                    break;
                }
            }
        }
    }
    assert!(forged.is_empty(), "{}", forged.join("\n\n"));
}
