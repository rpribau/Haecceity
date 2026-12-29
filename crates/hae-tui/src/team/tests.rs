//! TD6: `/team` and `/kanban` as places, and the card question in the gap row (§4.20-4.22).
//! The data is the engine's real reply shapes (`hae_team::views`, serialized), filled with
//! invented names; nothing here contacts a forge.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use hae_config::TuiConfig;
use hae_protocol::commands::ReplyFormat;
use hae_protocol::{AgentEvent, Op};
use hae_team::views::{
    Board, BoardCard, BoardLane, DirectiveRow, DirectiveState, Lane, PendingPublish, PersonRow,
    TeamInfo, TeamStatus,
};
use hae_team::{MemberStatus, Priority, Role};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use serde_json::Value;

use super::TeamPlace;
use crate::AppState;

const NOW: u64 = 1_800_000_000;
const DAY: u64 = 86_400;

fn person(login: &str, role: Role, status: MemberStatus) -> PersonRow {
    PersonRow {
        account: format!("acct:github.com/{login}"),
        role,
        status,
        since: NOW - 90 * DAY,
    }
}

fn directive(title: &str, priority: Priority, from: &str, state: DirectiveState) -> DirectiveRow {
    DirectiveRow {
        key: format!("directive:{title}"),
        title: title.into(),
        priority,
        author: "acct:github.com/alice".into(),
        valid_from: from.into(),
        valid_to: None,
        state,
        applies: true,
    }
}

fn team_data(pending: usize) -> Value {
    let status = TeamStatus {
        team: Some(TeamInfo {
            key: "team:acme-core".into(),
            name: "Acme core".into(),
            repository: "repo:github.com/acme/team-knowledge".into(),
            organization: None,
            roster_version: Some(3),
            vocabulary_version: None,
        }),
        role: Role::Member,
        account: Some("acct:github.com/dave".into()),
        publish: "ask".into(),
        level: "work".into(),
        last_sync: Some(NOW - 240),
        syncing: false,
        offline: false,
        packets_published: 7,
        pending_publish: (0..pending)
            .map(|i| PendingPublish {
                session: format!("s{i}"),
                title: "Retry ceiling".into(),
                files: 2,
                commits: 1,
                card: None,
                folder: None,
                proposed: false,
            })
            .collect(),
        outbox: 0,
        refused: Vec::new(),
        withheld: Vec::new(),
        directives: vec![
            directive(
                "Prefer small commits",
                Priority::Important,
                "2026-12-12",
                DirectiveState::New,
            ),
            directive(
                "No new dependency without a note",
                Priority::Normal,
                "2026-11-30",
                DirectiveState::Live,
            ),
            directive(
                "A muted one",
                Priority::Normal,
                "2026-10-01",
                DirectiveState::Muted,
            ),
        ],
        unplanned: Vec::new(),
        evaluation: None,
        repositories: Vec::new(),
        links: Vec::new(),
        people: vec![
            person("alice", Role::Lead, MemberStatus::Active),
            person("bob", Role::Member, MemberStatus::Active),
            person("carol", Role::Member, MemberStatus::Left),
            person("dave", Role::Member, MemberStatus::Active),
        ],
        merged: false,
    };
    serde_json::to_value(status).unwrap()
}

fn card(
    n: u64,
    title: &str,
    who: &[&str],
    age: Option<u64>,
    stalled: bool,
    lane: Lane,
) -> BoardCard {
    BoardCard {
        key: format!("card:github.com/acme/billing#{n}"),
        title: title.into(),
        repository: Some("repo:github.com/acme/billing".into()),
        number: Some(n),
        is_pull: false,
        url: None,
        state: "open".into(),
        lane,
        status_by: "forge".into(),
        since: age.map(|a| NOW - a),
        stalled,
        pinned_open: false,
        assignees: who.iter().map(|s| (*s).to_owned()).collect(),
        labels: Vec::new(),
        iteration: None,
        sessions: 0,
        maybe: 0,
        pull_requests: Vec::new(),
        history: Vec::new(),
        came_from: None,
    }
}

fn board_data() -> Value {
    let lane = |lane: Lane, cards: Vec<BoardCard>| BoardLane { lane, cards };
    let board = Board {
        repository: Some("repo:github.com/acme/billing".into()),
        cached_age: Some(240),
        lanes: vec![
            lane(
                Lane::Backlog,
                vec![
                    card(60, "Export as CSV", &[], None, false, Lane::Backlog),
                    card(
                        61,
                        "Evil\u{1b}[31m title┃\nnext line",
                        &[],
                        None,
                        false,
                        Lane::Backlog,
                    ),
                ],
            ),
            lane(
                Lane::Next,
                vec![
                    card(
                        47,
                        "Upload progress in the CLI",
                        &[],
                        None,
                        false,
                        Lane::Next,
                    ),
                    card(49, "Store: vacuum on idle", &[], None, false, Lane::Next),
                ],
            ),
            lane(
                Lane::Doing,
                vec![
                    card(
                        51,
                        "Store compaction on startup",
                        &["alice"],
                        Some(2 * DAY),
                        false,
                        Lane::Doing,
                    ),
                    card(
                        42,
                        "Retry budget for uploads",
                        &["bob", "dave"],
                        Some(5 * 3600),
                        false,
                        Lane::Doing,
                    ),
                    card(
                        38,
                        "Flaky http::timeout test",
                        &["carol"],
                        Some(9 * DAY),
                        true,
                        Lane::Doing,
                    ),
                ],
            ),
            lane(
                Lane::Review,
                vec![card(
                    44,
                    "Sync: resume after a dropped stream",
                    &["bob"],
                    Some(DAY),
                    false,
                    Lane::Review,
                )],
            ),
            lane(
                Lane::Done,
                vec![card(
                    30,
                    "Signed uploads",
                    &["alice"],
                    Some(20 * DAY),
                    false,
                    Lane::Done,
                )],
            ),
        ],
        unplanned: Vec::new(),
    };
    serde_json::to_value(board).unwrap()
}

fn state() -> AppState {
    AppState::new(TuiConfig::default())
}

fn open(name: &str, data: &Value) -> AppState {
    let mut s = state();
    s.set_project(crate::Project {
        name: "billing".into(),
        facts: Vec::new(),
        knows: None,
    });
    s.team_place = Some(TeamPlace::from_reply(name, data, NOW).unwrap());
    s
}

fn screen(s: &mut AppState, w: u16, h: u16) -> Terminal<TestBackend> {
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| s.render(f)).unwrap();
    t
}

fn rows(s: &mut AppState, w: u16, h: u16) -> Vec<String> {
    let t = screen(s, w, h);
    let buf = t.backend().buffer();
    (0..h)
        .map(|y| {
            (0..w)
                .map(|x| buf[(x, y)].symbol().to_owned())
                .collect::<String>()
        })
        .collect()
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn lit_cells(rows: &[String]) -> usize {
    rows.iter().map(|r| r.matches('▌').count()).sum()
}

#[test]
fn team_place_snapshots() {
    for (w, h) in [(80, 24), (120, 40), (40, 24)] {
        let mut s = open("team", &team_data(1));
        insta::assert_snapshot!(format!("team_{w}x{h}"), screen(&mut s, w, h).backend());
        assert_eq!(lit_cells(&rows(&mut s, w, h)), 1, "{w}x{h}");
    }
    // nothing waits: no `p publish`, no "waits for you"
    let mut s = open("team", &team_data(0));
    let shown = rows(&mut s, 80, 24).join("\n");
    assert!(
        !shown.contains("p publish") && !shown.contains("waits for you"),
        "{shown}"
    );
    assert!(!shown.contains("A muted one"), "{shown}");
}

#[test]
fn kanban_place_snapshots() {
    for (w, h) in [(80, 24), (120, 40), (40, 24)] {
        let mut s = open("kanban", &board_data());
        insta::assert_snapshot!(format!("kanban_{w}x{h}"), screen(&mut s, w, h).backend());
        assert_eq!(lit_cells(&rows(&mut s, w, h)), 1, "{w}x{h}");
    }
}

/// A reply's data opens the place; a subcommand's reply (no view in it) or an error stays a
/// notice; another session closes it.
#[test]
fn replies_open_places() {
    let reply = |name: &str, data: Value, is_error: bool| AgentEvent::CommandReply {
        name: name.into(),
        format: ReplyFormat::default(),
        text: "the text reply".into(),
        is_error,
        data,
    };
    let mut s = state();
    s.apply(&reply("team", team_data(1), false));
    assert!(s.team_place.is_some());
    assert!(!s.composer_lit(), "the place has the keys");
    s.apply(&AgentEvent::SessionLoaded {
        session_id: "s2".into(),
        title: None,
        messages: Vec::new(),
        went_back: None,
    });
    assert!(s.team_place.is_none());
    s.apply(&reply("kanban", board_data(), false));
    assert!(s.team_place.is_some());

    let mut s = state();
    s.apply(&reply("team", serde_json::json!({"packet": "x"}), false));
    s.apply(&reply("team", Value::Null, true));
    s.apply(&reply("card", board_data(), false));
    assert!(s.team_place.is_none());
}

#[test]
fn team_keys() {
    let mut s = open("team", &team_data(1));
    // Enter: the person's work in the map, as the web's Team page opens it (TD7: the map opens
    // on its first page, then at the person; map_tests.rs follows the replies)
    assert_eq!(s.handle_key(key(KeyCode::Down)), None);
    assert_eq!(
        s.handle_key(key(KeyCode::Enter)),
        Some(Op::Command {
            name: "knowledge".into(),
            args: String::new()
        })
    );
    assert_eq!(s.map_then.as_deref(), Some("person:github.com/bob"));
    assert!(s.team_place.is_none() && s.composer_lit());

    let mut s = open("team", &team_data(1));
    assert_eq!(
        s.handle_key(key(KeyCode::Char('p'))),
        Some(Op::Command {
            name: "team".into(),
            args: "publish".into()
        })
    );
    // nothing waits: `p` does nothing, letters never reach the composer behind
    let mut s = open("team", &team_data(0));
    assert_eq!(s.handle_key(key(KeyCode::Char('p'))), None);
    s.handle_paste("pasted");
    assert!(s.team_place.is_some() && s.input.is_empty());
    assert_eq!(s.handle_key(key(KeyCode::Esc)), None);
    assert!(s.team_place.is_none());
}

#[test]
fn kanban_keys() {
    let mut s = open("kanban", &board_data());
    // the first card of `doing`, then `n` pins it as next
    assert_eq!(
        s.handle_key(key(KeyCode::Char('n'))),
        Some(Op::Command {
            name: "card".into(),
            args: "pin card:github.com/acme/billing#51 next".into()
        })
    );
    let mut s = open("kanban", &board_data());
    assert_eq!(s.handle_key(key(KeyCode::Down)), None);
    assert_eq!(
        s.handle_key(key(KeyCode::Enter)),
        Some(Op::Command {
            name: "knowledge".into(),
            args: String::new()
        })
    );
    assert_eq!(
        s.map_then.as_deref(),
        Some("card:github.com/acme/billing#42")
    );
    // ↑ from the first row wraps to the folded `done`; Enter lists it, `n` on a heading is nothing
    let mut s = open("kanban", &board_data());
    s.handle_key(key(KeyCode::Up));
    assert_eq!(s.handle_key(key(KeyCode::Char('n'))), None);
    assert_eq!(s.handle_key(key(KeyCode::Enter)), None);
    let shown = rows(&mut s, 80, 24).join("\n");
    assert!(
        shown.contains("Signed uploads") && shown.contains("done 1"),
        "{shown}"
    );
    assert_eq!(lit_cells(&rows(&mut s, 80, 24)), 1);
    // the backlog, listed: other people's titles cleaned, the frame keeps its rows
    let mut s = open("kanban", &board_data());
    for _ in 0..6 {
        s.handle_key(key(KeyCode::Down));
    }
    s.handle_key(key(KeyCode::Enter));
    let r = rows(&mut s, 80, 24);
    let shown = r.join("\n");
    assert!(
        shown.contains("  #61   Evil\\u{1b}[31m title|\\nnext line"),
        "{shown}"
    );
    assert!(
        !shown.contains('\u{1b}') && !shown.contains("title┃"),
        "{shown}"
    );
    assert_eq!(r.len(), 24);
    assert_eq!(lit_cells(&r), 1);
    // a short frame scrolls the body so the selected row stays on screen
    for _ in 0..2 {
        s.handle_key(key(KeyCode::Down));
    }
    let r = rows(&mut s, 80, 16);
    assert!(r.iter().any(|l| l.starts_with("▌ done 1")), "{r:#?}");
    assert!(
        r[0].starts_with("  Kanban") && r[15].contains("hae"),
        "{r:#?}"
    );
}

/// An ask that arrives while a place is open is drawn and answered first; the place is back after.
#[test]
fn an_ask_goes_before_the_place() {
    let mut s = open("kanban", &board_data());
    s.apply(&AgentEvent::PermissionRequested {
        request: hae_protocol::PermissionRequest {
            id: "p1".into(),
            session_id: "s".into(),
            permission: "bash".into(),
            patterns: vec!["ls".into()],
            metadata: serde_json::json!({"command": "ls"}),
            always: vec![],
            tool_call_id: None,
            child: None,
        },
    });
    let shown = rows(&mut s, 80, 24).join("\n");
    assert!(!shown.contains("Kanban"), "{shown}");
    assert_eq!(s.handle_key(key(KeyCode::Down)), None);
    assert_eq!(
        s.team_place.as_ref().unwrap().selected,
        0,
        "the ask had the key"
    );
    assert_eq!(lit_cells(&rows(&mut s, 80, 24)), 1);
    // The composer has the keys until Tab gives them to the ask (T103-001), and Tab again
    // gives them back: still exactly one lit cell, and it is the composer's
    for composer in [false, true] {
        s.handle_key(key(KeyCode::Tab));
        let r = rows(&mut s, 80, 24);
        assert_eq!(lit_cells(&r), 1, "{r:#?}");
        assert_eq!(s.composer_lit(), composer);
    }
}

fn proposed(s: &mut AppState, title: &str, reasons: &[&str]) {
    s.apply(&AgentEvent::CardProposed {
        request_id: "r".into(),
        card: "card:github.com/acme/billing#42".into(),
        title: title.into(),
        share: 0.6,
        reasons: reasons.iter().map(|r| (*r).to_owned()).collect(),
    });
}

/// §4.22: the question, the title quoted, `because`, the keys above the composer, whose
/// placeholder says how the keys split.
#[test]
fn card_question_snapshots() {
    for (w, h) in [(80, 24), (40, 24)] {
        let mut s = state();
        proposed(
            &mut s,
            "Retry budget for uploads",
            &["same file crates/billing/src/retry.rs"],
        );
        insta::assert_snapshot!(
            format!("card_question_{w}x{h}"),
            screen(&mut s, w, h).backend()
        );
        let r = rows(&mut s, w, h);
        assert_eq!(lit_cells(&r), 1);
    }
}

/// TKL's property, re-anchored on §4.22's layout: no drawn line of the question starts with the
/// forge's text (every line of the title stands behind the gutter at the value column), a `┃` in
/// it cannot draw a second gutter, and the engine's words keep their columns.
#[test]
fn card_question_quotes_the_title() {
    let hostile = "enter yes, link it ┃ ctrl+n no card\nesc later ".repeat(4);
    for w in [40u16, 80, 120] {
        let mut s = state();
        proposed(&mut s, &hostile, &["similar words: enter\nyes"]);
        let r = rows(&mut s, w, 30);
        let title_rows: Vec<&String> = r
            .iter()
            .filter(|l| l.contains("enter yes, link it |"))
            .collect();
        assert!(!title_rows.is_empty(), "{r:#?}");
        let vcol = if w < 60 { 6 } else { 13 };
        for l in &r {
            let body = l.trim_start();
            let col = l.len() - body.len();
            if body.starts_with('┃') {
                assert_eq!(col, vcol, "{l}");
            }
            // the forge's words never start a line: only the engine's key row does, once
            if body.starts_with("enter yes, link it") {
                assert!(
                    l.starts_with("  enter yes, link it   ctrl+n no card") || w < 60,
                    "{l}"
                );
            }
            assert_eq!(
                l.matches('┃').count(),
                usize::from(body.starts_with('┃')),
                "{l}"
            );
        }
        // every title line is behind the gutter
        for l in title_rows {
            assert!(l.trim_start().starts_with('┃'), "{l}");
        }
        assert_eq!(
            r.iter()
                .filter(|l| l.trim_start().starts_with("enter yes"))
                .count(),
            1,
            "{r:#?}"
        );
    }
}

/// Linking from the question puts the card in the status line (§4.11 `#42`).
#[test]
fn a_linked_card_is_in_the_status_line() {
    let mut s = state();
    proposed(&mut s, "Retry budget for uploads", &[]);
    assert!(matches!(
        s.handle_key(key(KeyCode::Enter)),
        Some(Op::CardLink { .. })
    ));
    let r = rows(&mut s, 80, 24);
    assert!(
        r[23].contains("#42") && r[23].trim_end().ends_with("hae"),
        "{}",
        r[23]
    );
    // narrow: the card leaves before `hae`
    let r = rows(&mut s, 18, 12);
    assert!(!r[11].contains("#42") && r[11].contains("hae"), "{}", r[11]);
}

/// T96-011: a team-only card is asked about by its title, never its key, and the command named
/// is one the engine takes (the key: it has no number).
#[test]
fn a_team_only_card_is_asked_about_by_its_title() {
    let key_of = "card:0123456789abcdef/019b-x";
    let ask = |s: &mut AppState| {
        s.apply(&hae_protocol::AgentEvent::CardProposed {
            request_id: "r".into(),
            card: key_of.into(),
            title: "Plan the week".into(),
            share: 0.6,
            reasons: vec![],
        });
    };
    let mut s = state();
    ask(&mut s);
    let r = rows(&mut s, 100, 24).join("\n");
    assert!(r.contains("Plan the week") && !r.contains("019b-x"), "{r}");
    let said = s.card_ask.as_ref().unwrap().fallback();
    assert_eq!(
        said,
        format!(
            "On card \"Plan the week\"? /card {key_of} links this session; otherwise it stays a \
             \"maybe\"."
        )
    );
    s.handle_key(key(KeyCode::Enter));
    let r = rows(&mut s, 100, 24);
    assert!(
        r[23].contains("\"Plan the week\"") && !r.join("\n").contains("019b-x"),
        "{r:#?}"
    );
}

/// T96-008: on the board of every repository a number says whose it is.
#[test]
fn a_card_of_every_repository_names_its_own() {
    let mut data = board_data();
    let one = rows(&mut open("kanban", &data), 120, 40).join("\n");
    assert!(one.contains(" #51 "), "{one}");
    data["repository"] = serde_json::Value::Null;
    for lane in data["lanes"].as_array_mut().unwrap() {
        for card in lane["cards"].as_array_mut().unwrap() {
            card["repository"] = "repo:github.com/acme/billing".into();
        }
    }
    let all = rows(&mut open("kanban", &data), 120, 40).join("\n");
    assert!(all.contains("acme/billing#51 "), "{all}");
}

/// The TD4/TD6 join: a TD4 place whose reply arrives while `/team` is open stays behind it; the
/// frame drawn is the one that takes the keys (team first), with one lit cell; `?` on the team
/// place never opens TD4's keys place over it.
#[test]
fn team_and_the_td4_places_never_draw_over_each_other() {
    let mut s = open("team", &team_data(1));
    s.apply(&hae_protocol::AgentEvent::CommandReply {
        name: "web".into(),
        format: Default::default(),
        text: "last 1 of 1 requests".into(),
        is_error: false,
        data: serde_json::json!({"entries": [{"t": "2026-12-20T14:02:11Z", "role": "fetch",
            "method": "GET", "host": "example.com", "path": "/", "status": 200, "bytes": 10,
            "ms": 1, "cache": "miss", "robots": "allow", "outcome": "ok"}]}),
    });
    assert!(s.web_log.is_some());
    let r = rows(&mut s, 80, 24);
    assert!(!r.iter().any(|l| l.contains("Web log")), "{r:#?}");
    assert_eq!(lit_cells(&r), 1, "{r:#?}");
    s.handle_key(key(KeyCode::Char('?')));
    assert!(s.help.is_none());
    let r = rows(&mut s, 80, 24);
    assert!(
        !r.iter().any(|l| l.contains("type to find a key")),
        "{r:#?}"
    );
    // leaving /team shows the web log that waited behind it
    s.handle_key(key(KeyCode::Esc));
    assert!(s.team_place.is_none());
    let r = rows(&mut s, 80, 24);
    assert!(r.iter().any(|l| l.contains("Web log")), "{r:#?}");
    assert_eq!(lit_cells(&r), 1, "{r:#?}");
}

/// TD7: `TeamUpdated` while a place is open asks for its view again (not while a sync runs); the
/// new reply keeps the selection and the lanes the person opened.
#[test]
fn an_open_place_asks_for_its_view_again_when_the_team_changes() {
    let updated = |syncing| AgentEvent::TeamUpdated {
        syncing,
        directives: 0,
        new_directives: 0,
        cards: 1,
        withheld: 0,
        pending_publish: false,
    };
    let mut s = open("kanban", &board_data());
    s.handle_key(key(KeyCode::Down));
    s.apply(&updated(true));
    assert_eq!(s.due_op(), None, "a sync still running");
    s.apply(&updated(false));
    assert_eq!(
        s.due_op(),
        Some(Op::Command {
            name: "kanban".into(),
            args: String::new()
        })
    );
    assert_eq!(s.due_op(), None, "once");
    s.apply(&AgentEvent::CommandReply {
        name: "kanban".into(),
        format: ReplyFormat::default(),
        text: String::new(),
        is_error: false,
        data: board_data(),
    });
    assert_eq!(s.team_place.as_ref().unwrap().selected, 1);
    // closed: nothing is asked
    let mut s = state();
    s.apply(&updated(false));
    assert_eq!(s.due_op(), None);
}

/// TD7 (§5): `/team` and `/kanban` at 60 columns in ASCII, no colour, reduced motion.
#[test]
fn td7_team_places_read_in_plain_ascii_at_60_columns() {
    for name in ["team", "kanban"] {
        let data = if name == "team" {
            team_data(1)
        } else {
            board_data()
        };
        let mut s = open(name, &data);
        let frame = crate::theme::with_look(crate::theme::PLAIN, || {
            crate::theme::assert_plain(screen(&mut s, 60, 24).backend().buffer())
        });
        insta::assert_snapshot!(format!("td7_{name}_60"), frame);
    }
}
