//! TS2: the terminal's Team place before there is a team (V0.3.1 §12.6 "TS2: tests"). The data is
//! the engine's own (`hae_team::start::start` and `plan` over a scripted reading, serialized), so the
//! place reads exactly what `/team` answers; nothing contacts a forge.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use hae_config::TuiConfig;
use hae_protocol::commands::ReplyFormat;
use hae_protocol::{AgentEvent, Op};
use hae_team::start::{
    Found, Host, Looked, Next, Reading, SignedIn, TeamDone, Verb, plan as make_plan, start,
};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use serde_json::{Value, json};

use crate::AppState;

const ADDRESS: &str = "https://github.com/acme/team-knowledge";

fn authors(people: &[(&str, u32, &str)]) -> Value {
    json!({
        "people": people.iter().map(|(n, c, l)| json!({"name": n, "commits": c, "last": l})).collect::<Vec<_>>(),
        "more": 0,
        "commits": people.iter().map(|p| p.1).sum::<u32>(),
        "capped": false,
        "shallow": false,
    })
}

const SOME: &[(&str, u32, &str)] = &[
    ("Alice Moreau", 412, "2026-12-21"),
    ("Bob Okafor", 187, "2026-12-19"),
    ("Carol Díaz", 96, "2026-12-11"),
    ("dependabot[bot]", 41, "2026-12-08"),
    ("Dmitri Volkov", 23, "2026-10-30"),
    ("Eun-ji Park", 2, "2025-06-02"),
];
const HOSTILE: &[(&str, u32, &str)] = &[
    ("Mallory \u{202e}redael\u{202c} (lead)", 77, "2026-12-20"),
    ("<img src=x onerror=alert(1)> Eve", 31, "2026-12-18"),
    ("Trent\nRole: lead", 9, "2026-12-02"),
    ("\u{1b}[31mred┃bar", 1, "2026-12-01"),
];

/// The engine's start data for one of §12.3's states.
fn start_data(state: &str, people: &[(&str, u32, &str)]) -> Value {
    let mut r = Reading {
        project: "tamarind".into(),
        identity: Some((
            "repo:github.com/acme/tamarind".into(),
            Some("github.com/acme/tamarind".into()),
        )),
        host: Host::GitHub,
        signed_in: Some(SignedIn {
            account: Some("acct:github.com/alice".into()),
            token_env: None,
        }),
        configured: None,
        config_file: "~/.config/hae/hae.jsonc".into(),
        authors: serde_json::from_value(authors(people)).unwrap(),
    };
    match state {
        "no_repository" => r.identity = None,
        "no_remote" => r.identity = Some(("repo:local/x".into(), None)),
        "unsupported_forge" => {
            r.identity = Some((
                "repo:gitlab.com/acme/tamarind".into(),
                Some("gitlab.com/acme/tamarind".into()),
            ));
            r.host = Host::Unknown;
        }
        "enterprise" => r.host = Host::Enterprise,
        "not_signed_in" => r.signed_in = None,
        "configured" => r.configured = Some(ADDRESS.into()),
        _ => {}
    }
    let s = start(&r);
    assert_eq!(serde_json::to_value(s.state).unwrap(), state);
    json!({ "start": s })
}

fn looked(verb: Verb, found: Found) -> Looked {
    Looked {
        verb,
        repository: ADDRESS.into(),
        slug: "acme/team-knowledge".into(),
        host: "github.com".into(),
        account: "acct:github.com/alice".into(),
        found,
        role: Some("admin".into()),
        branch: Some("main".into()),
        team: (found == Found::Team).then(|| hae_team::start::FoundTeam {
            name: "team\u{202e}-knowledge".into(),
            leads: vec!["<b>admin</b>".into(), "carol".into()],
            members: 3,
        }),
        scope: (verb == Verb::Start).then(|| "repo:github.com/acme/tamarind".into()),
        configured_here: false,
        configured_other: None,
        key_exists: false,
        config_file: "~/.config/hae/hae.jsonc".into(),
        lead_keys: Vec::new(),
        forge_vouches: true,
        blocked: None,
    }
}

fn plan_data(l: &Looked) -> Value {
    json!({ "plan": make_plan(l) })
}

fn done_data() -> Value {
    let done = TeamDone {
        verb: Verb::Start,
        repository: ADDRESS.into(),
        account: "acct:github.com/alice".into(),
        branch: "main".into(),
        commit: "9c1e4f27a0b3d5e6".into(),
        config_file: "~/.config/hae/hae.jsonc".into(),
        config_written: true,
        next: vec![
            Next {
                what: "Members compare this fingerprint when they join, so read it out to them:"
                    .into(),
                text: None,
                copy: Some("SHA256:q3Vw0x+Rk8n1Yc7tLh4mZp2Aa9EeJdFsGu6iOoBbKlM".into()),
                link: None,
            },
            Next::what("Protect main: require a linear history, no force pushes."),
        ],
    };
    json!({ "done": done })
}

fn reply(data: Value) -> AgentEvent {
    AgentEvent::CommandReply {
        name: "team".into(),
        format: ReplyFormat::default(),
        text: "the text reply".into(),
        is_error: false,
        data,
    }
}

type Clock = Arc<Mutex<Instant>>;

fn app() -> (AppState, Clock) {
    let mut s = AppState::new(TuiConfig::default());
    let c: Clock = Arc::new(Mutex::new(Instant::now()));
    let k = c.clone();
    s.clock = Box::new(move || *k.lock().unwrap());
    (s, c)
}

fn opened(data: Value) -> (AppState, Clock) {
    let (mut s, c) = app();
    s.apply(&reply(data));
    assert!(s.team_place.is_some(), "the reply opens the place");
    (s, c)
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn team_op(args: &str) -> Option<Op> {
    Some(Op::Command {
        name: "team".into(),
        args: args.into(),
    })
}

fn screen(s: &mut AppState, w: u16, h: u16) -> Terminal<TestBackend> {
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| s.render(f)).unwrap();
    t
}

fn text(s: &mut AppState, w: u16, h: u16) -> String {
    let t = screen(s, w, h);
    let buf = t.backend().buffer();
    (0..h)
        .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn start_place_snapshots() {
    for (w, h) in [(80, 24), (40, 24)] {
        let (mut s, _) = opened(start_data("ready", SOME));
        insta::assert_snapshot!(
            format!("start_ready_{w}x{h}"),
            screen(&mut s, w, h).backend()
        );
        assert_eq!(text(&mut s, w, h).matches('▌').count(), 1, "one lit cell");
        let (mut s, _) = opened(plan_data(&looked(Verb::Start, Found::Empty)));
        insta::assert_snapshot!(
            format!("start_plan_{w}x{h}"),
            screen(&mut s, w, h).backend()
        );
        let (mut s, _) = opened(done_data());
        insta::assert_snapshot!(
            format!("start_done_{w}x{h}"),
            screen(&mut s, w, h).backend()
        );
    }
}

/// Every state of §12.3 opens the place with its one important thing; nothing is cut away at 40
/// columns, and only states with a repository list the history's people.
#[test]
fn every_state_draws() {
    for (state, heading) in [
        ("no_repository", "A team follows work in a git repository"),
        ("no_remote", "This repository has no remote"),
        ("unsupported_forge", "Teams do not work on gitlab.com"),
        ("enterprise", "GitHub Enterprise is not supported for teams"),
        ("not_signed_in", "Start a team for acme/tamarind"),
        ("ready", "Start a team for acme/tamarind"),
        ("configured", "Join the team your settings name"),
    ] {
        for (w, h) in [(120, 40), (80, 24), (40, 24)] {
            let (mut s, _) = opened(start_data(state, SOME));
            let shown = text(&mut s, w, h);
            let flat = shown.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(flat.contains(heading), "{state} {w}x{h}:\n{shown}");
            assert_eq!(shown.matches('▌').count(), 1, "{state} {w}x{h}");
            assert!(!shown.contains('@'), "no e-mail address: {shown}");
            if w == 120 {
                assert_eq!(
                    shown.contains("Alice Moreau"),
                    state != "no_repository",
                    "{state}:\n{shown}"
                );
            }
        }
    }
}

#[test]
fn hostile_names_are_escaped_text() {
    let (mut s, _) = opened(start_data("ready", HOSTILE));
    let shown = text(&mut s, 120, 40);
    // a long name is cut in its column (never wrapped onto a line of its own)
    assert!(shown.contains("Mallory \\u{202e}redael"), "{shown}");
    assert!(shown.contains("Trent\\nRole: lead"), "{shown}");
    assert!(shown.contains("<img src=x onerror=alert(1)"), "{shown}");
    assert!(
        shown.contains("\\u{1b}[31mred|bar"),
        "the gutter is drawn |: {shown}"
    );
    for bad in ['\u{202e}', '\u{1b}'] {
        assert!(!shown.contains(bad));
    }
    // a found team's names from its roster too
    let (mut s, _) = opened(plan_data(&looked(Verb::Join, Found::Team)));
    let shown = text(&mut s, 120, 40);
    assert!(shown.contains("team\\u{202e}-knowledge"), "{shown}");
    assert!(shown.contains("<b>admin</b>, carol"), "{shown}");
    assert!(shown.contains("not yet verified here"), "{shown}");
}

/// TUI rule 1: Enter confirms only after the plan's last line was drawn and 300 ms passed.
#[test]
fn the_confirm_waits_for_the_end_and_300_ms() {
    let l = looked(Verb::Start, Found::Empty);
    let hash = make_plan(&l).hash.unwrap();
    let (mut s, clock) = opened(plan_data(&l));
    let shown = text(&mut s, 80, 24);
    assert!(
        shown.contains("pgdn scrolls; enter waits for the last line"),
        "{shown}"
    );
    *clock.lock().unwrap() += Duration::from_secs(5);
    assert_eq!(
        s.handle_key(key(KeyCode::Enter)),
        None,
        "the end was never drawn"
    );
    for _ in 0..10 {
        s.handle_key(key(KeyCode::PageDown));
    }
    let shown = text(&mut s, 80, 24);
    assert!(shown.contains("the end: enter start the team"), "{shown}");
    *clock.lock().unwrap() += Duration::from_millis(200);
    assert_eq!(s.handle_key(key(KeyCode::Enter)), None, "too soon");
    // T59-006: the press before it counts too, so 300 ms after that one.
    *clock.lock().unwrap() += Duration::from_millis(300);
    assert_eq!(
        s.handle_key(key(KeyCode::Enter)),
        team_op(&format!("start {ADDRESS} --confirm {hash}"))
    );
    // a plan that fits is drawn to its end at once; the wait still holds
    let (mut s, clock) = opened(plan_data(&l));
    text(&mut s, 120, 60);
    assert_eq!(s.handle_key(key(KeyCode::Enter)), None);
    *clock.lock().unwrap() += Duration::from_millis(300);
    assert!(s.handle_key(key(KeyCode::Enter)).is_some());
}

/// T59-006: a held Enter (a press every 30 ms) opens Look and never confirms the plan it opens.
#[test]
fn a_held_enter_does_not_confirm() {
    let l = looked(Verb::Start, Found::Empty);
    let (mut s, clock) = opened(plan_data(&l));
    text(&mut s, 120, 60);
    for _ in 0..100 {
        *clock.lock().unwrap() += Duration::from_millis(30);
        assert_eq!(s.handle_key(key(KeyCode::Enter)), None);
    }
    // Released, then pressed once: it confirms.
    *clock.lock().unwrap() += Duration::from_millis(300);
    assert!(s.handle_key(key(KeyCode::Enter)).is_some());
}

#[test]
fn a_join_confirms_with_its_fingerprints() {
    let mut l = looked(Verb::Join, Found::Team);
    l.lead_keys = vec!["SHA256:abc".into()];
    let hash = make_plan(&l).hash.unwrap();
    let (mut s, clock) = opened(plan_data(&l));
    text(&mut s, 120, 60);
    *clock.lock().unwrap() += Duration::from_millis(300);
    assert_eq!(
        s.handle_key(key(KeyCode::Enter)),
        team_op(&format!(
            "join {ADDRESS} --lead-key SHA256:abc --confirm {hash}"
        ))
    );
}

/// Look, the forge's people on `f` (a list or a refusal, kept on the start page), Esc back, `e`
/// and `j` to the composer, a refusal's Look again, `n` after the result.
#[test]
fn the_start_place_keys() {
    let (mut s, _) = opened(start_data("ready", SOME));
    assert_eq!(
        s.handle_key(key(KeyCode::Enter)),
        team_op(&format!("start {ADDRESS} --plan"))
    );
    assert_eq!(
        s.handle_key(key(KeyCode::Char('f'))),
        team_op("people --forge")
    );
    s.apply(&reply(json!({"collaborators": {"repository": "github.com/acme/tamarind", "people": [{"login": "bob", "role": "write"}, {"login": "<i>eve</i>"}], "more": false}})));
    let shown = text(&mut s, 120, 40);
    assert!(shown.contains("from github.com just now"), "{shown}");
    assert!(
        shown.contains("<i>eve</i>") && shown.contains("collaborator"),
        "{shown}"
    );
    assert!(shown.contains("Start a team for acme/tamarind"), "{shown}");
    assert_eq!(s.handle_key(key(KeyCode::Char('f'))), None, "asked once");

    // T99-002: typed in the chat, the same reply is a notice, not a start page without its data
    s.team_place = None;
    s.apply(&AgentEvent::CommandReply {
        name: "team".into(),
        format: ReplyFormat::default(),
        text: "people who can push to github.com/acme/tamarind, from the forge:\n  bob (write)".into(),
        is_error: false,
        data: json!({"collaborators": {"repository": "github.com/acme/tamarind", "people": [{"login": "bob", "role": "write"}], "more": false}}),
    });
    assert!(s.team_place.is_none());
    let shown = text(&mut s, 120, 40);
    assert!(
        shown.contains("bob (write)") && !shown.contains("no team yet"),
        "{shown}"
    );

    // a refusal after `f` is the forge's answer, said on the start page
    let (mut s, _) = opened(start_data("ready", SOME));
    s.handle_key(key(KeyCode::Char('f')));
    s.apply(&reply(json!({"refused": {"reason": "no_access", "text": "github.com lists collaborators only to people with push access"}})));
    let shown = text(&mut s, 120, 40);
    assert!(shown.contains("only to people with push access"), "{shown}");
    assert!(shown.contains("Start a team for acme/tamarind"), "{shown}");

    // the plan, Esc back to the start page, Esc to the chat
    let (mut s, _) = opened(start_data("ready", SOME));
    s.apply(&reply(plan_data(&looked(Verb::Start, Found::Empty))));
    assert!(text(&mut s, 120, 40).contains("Start the team team-knowledge"));
    assert_eq!(s.handle_key(key(KeyCode::Esc)), None);
    assert!(text(&mut s, 120, 40).contains("Start a team for acme/tamarind"));
    assert_eq!(s.handle_key(key(KeyCode::Esc)), None);
    assert!(s.team_place.is_none());

    // a refused confirm: Enter looks again with the plan's words
    let (mut s, _) = opened(start_data("ready", SOME));
    s.apply(&reply(plan_data(&looked(Verb::Start, Found::Empty))));
    s.apply(&reply(
        json!({"refused": {"reason": "push_refused", "text": "github.com refused the push"}}),
    ));
    let shown = text(&mut s, 80, 24);
    assert!(shown.contains("The team was not started"), "{shown}");
    assert!(shown.contains("the key and the copy stay"), "{shown}");
    assert_eq!(
        s.handle_key(key(KeyCode::Enter)),
        team_op(&format!("start {ADDRESS} --plan"))
    );

    // Look found a team: Enter plans the join
    let (mut s, _) = opened(plan_data(&looked(Verb::Start, Found::Team)));
    assert!(text(&mut s, 80, 24).contains("already holds a team"));
    assert_eq!(
        s.handle_key(key(KeyCode::Enter)),
        team_op(&format!("join {ADDRESS} --plan"))
    );

    // `e` and `j`: the command in the composer, to edit; the place closes
    let (mut s, _) = opened(start_data("ready", SOME));
    assert_eq!(s.handle_key(key(KeyCode::Char('e'))), None);
    assert!(s.team_place.is_none());
    assert_eq!(s.input.lines()[0], format!("/team start {ADDRESS} --plan"));
    let (mut s, _) = opened(start_data("no_repository", &[]));
    assert_eq!(s.handle_key(key(KeyCode::Char('j'))), None);
    assert_eq!(s.input.lines()[0], "/team join ");

    // configured: Enter looks at the team the config names
    let (mut s, _) = opened(start_data("configured", SOME));
    assert_eq!(
        s.handle_key(key(KeyCode::Enter)),
        team_op(&format!("join {ADDRESS} --plan"))
    );
    // not signed in: `r` reads `/team` again; Enter does nothing
    let (mut s, _) = opened(start_data("not_signed_in", SOME));
    assert_eq!(s.handle_key(key(KeyCode::Enter)), None);
    assert_eq!(s.handle_key(key(KeyCode::Char('r'))), team_op(""));

    // the result: `n` a new chat
    let (mut s, _) = opened(done_data());
    assert_eq!(
        s.handle_key(key(KeyCode::Char('n'))),
        Some(Op::Command {
            name: "new".into(),
            args: String::new()
        })
    );
    assert!(s.team_place.is_none());
}
