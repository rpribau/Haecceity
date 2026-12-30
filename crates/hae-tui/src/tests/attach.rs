//! AT6 (docs/design/ATTACH-STEER-IMAGES.md §5.2, §8.2, §8.3, §9.5, §10.4): the terminal's `/attach`,
//! `@` completion, steer, picture rows and snippets, drawn to the approved mock
//! (`docs/design/tui-mock/attach-*`). No state opens a file: the sizes are a look at the disk.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hae_protocol::commands::ReplyFormat;
use hae_protocol::{AttachKind, AttachRef, Attached, Picture};
use serde_json::Value;
use unicode_width::UnicodeWidthStr;

use super::*;
use crate::theme::{Depth, Look, Motion, Theme};

const ASKED: &str =
    "The retry message is cut off at phone width. Fix it, and check it with screenshots at 320 px.";
const CUT: &str = "[Tool execution was interrupted]";

/// A folder of the test's own with the mock's files; the parent process's HOME is the test home.
fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("hae-at6-{}-{name}", std::process::id()));
    for (path, bytes) in [
        ("panel/shots/320-before.png", 116_000),
        ("panel/src/UploadRow.tsx", 6_200),
        ("docs/PANEL.md", 2_100),
        ("logs/build.log", 5_300_000),
        ("a name with spaces.md", 12),
    ] {
        let at = dir.join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::File::create(at).unwrap().set_len(bytes).unwrap();
    }
    dir
}

fn chat(dir: &str) -> AppState {
    let mut s = state();
    s.set_models(vec![
        ModelChoice {
            id: "claude-subscription/sonnet-5.6".into(),
            name: Some("sonnet-5.6".into()),
            reasoning: true,
            images: Some(true),
            ..ModelChoice::default()
        },
        ModelChoice {
            id: "nvidia/nemotron-3-ultra".into(),
            name: Some("nemotron-3-ultra".into()),
            reasoning: true,
            images: Some(false),
            ..ModelChoice::default()
        },
    ]);
    session(&mut s);
    model(&mut s, "claude-subscription/sonnet-5.6");
    s.set_subagents(vec![("scout".into(), true)], project(dir));
    s.set_builtins(vec![SNIPPET]);
    let at = Instant::now();
    s.clock = Box::new(move || at);
    s
}

const SNIPPET: CommandDef = CommandDef {
    name: "snippet",
    summary: "list, show, save or delete your prompt snippets",
    takes_args: true,
    busy: Busy::Now,
    ..CommandDef::DEFAULT
};

fn model(s: &mut AppState, id: &str) {
    s.apply(&AgentEvent::SettingsChanged {
        agent: "build".into(),
        model: id.into(),
        thinking: true,
        reasoning_budget: None,
    });
}

fn later(s: &mut AppState, by: Duration) {
    let at = (s.clock)() + by;
    s.clock = Box::new(move || at);
}

fn enter(s: &mut AppState) -> Option<Op> {
    s.handle_key(key(KeyCode::Enter))
}

fn ctrl_s(s: &mut AppState) -> Option<Op> {
    s.handle_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL))
}

fn line(s: &mut AppState, text: &str) {
    typed(s, text);
    assert_eq!(enter(s), None);
}

/// The question the tick sends, and the engine's answer to it.
fn answer(s: &mut AppState, asked: &str, data: Value) {
    assert_eq!(question(s).as_deref(), Some(asked));
    reply(s, asked, "", false, data);
}

fn question(s: &mut AppState) -> Option<String> {
    match s.due_op()? {
        Op::Command { name, args } => Some(format!("{name} {args}")),
        op => panic!("{op:?}"),
    }
}

fn reply(s: &mut AppState, asked: &str, text: &str, is_error: bool, data: Value) {
    s.apply(&AgentEvent::CommandReply {
        name: asked.split(' ').next().unwrap().into(),
        format: ReplyFormat::Plain,
        text: text.into(),
        is_error,
        data,
    });
}

fn call(s: &mut AppState, id: &str, name: &str, args: Value) {
    s.apply(&AgentEvent::ToolCallStarted {
        call: ToolCall {
            id: id.into(),
            name: name.into(),
            arguments: args.to_string(),
        },
    });
}

fn done(s: &mut AppState, id: &str, output: &str, is_error: bool, metadata: Value) {
    s.apply(&AgentEvent::ToolCallFinished {
        call_id: id.into(),
        title: String::new(),
        output: output.into(),
        is_error,
        metadata,
    });
}

/// The turn of the mock's steer frames: two reads and a running command.
fn working(s: &mut AppState) {
    typed(s, ASKED);
    enter(s);
    s.apply(&AgentEvent::TurnStarted);
    call(
        s,
        "c1",
        "bash",
        json!({"command": "npm run shots -- --width 320"}),
    );
    later(s, Duration::from_secs(14));
}

fn picture(unsent: bool) -> Value {
    json!({"media_type": "image/png", "width": 640, "height": 1040, "bytes": 116_000,
        "sha256": "0".repeat(64), "unsent": unsent})
}

fn attached(kind: AttachKind, path: &str, bytes: u64) -> Attached {
    Attached {
        kind,
        name: path.rsplit('/').next().unwrap().into(),
        path: Some(path.into()),
        url: None,
        bytes,
        picture: None,
        refused: None,
        note: None,
    }
}

const WIDTHS: &str = "Take screenshots of the panel at 320, 768 and 1280 px, light and dark. Read each one. List what is cut off, overlaps or changed since the last run, with the width.";

fn snippet_ask(old: Option<&str>, text: &str) -> PermissionRequest {
    let mut metadata = json!({
        "name": "check-widths", "description": "Screenshots at 320, 768 and 1280, compared",
        "text": text, "because": "The agent wrote this."
    });
    if let Some(old) = old {
        metadata["old_text"] = json!(old);
        metadata["old_description"] = metadata["description"].clone();
    }
    request("p1", Some("c9"), "snippet", metadata)
}

fn four(s: &mut AppState) {
    for (path, said) in [
        (
            "panel/shots/320-before.png",
            json!({"refused": "panel/shots/320-before.png is not a folder."}),
        ),
        (
            "panel/",
            json!({"path": "panel", "state": "known", "files": 214}),
        ),
        (
            "docs/PANEL.md",
            json!({"refused": "docs/PANEL.md is not a folder."}),
        ),
    ] {
        line(s, &format!("/attach {path}"));
        answer(s, &format!("attach folder {path} --json"), said);
    }
    line(s, "/attach https://example.org/retry-after");
}

fn states() -> Vec<(&'static str, AppState)> {
    let new = |name: &str| chat(&format!("states-{name}"));
    let mut out = Vec::new();

    let mut s = new("one");
    line(&mut s, "/attach panel/shots/320-before.png");
    out.push(("attach_one", s));

    let mut s = new("four");
    four(&mut s);
    typed(&mut s, "Why is the message cut off?");
    out.push(("attach_four", s));

    let mut s = new("list");
    four(&mut s);
    line(&mut s, "/attach logs/build.log");
    line(&mut s, "/attach");
    out.push(("attach_list", s));

    let mut s = new("refused");
    std::fs::create_dir_all(home().join(".ssh")).unwrap();
    std::fs::write(home().join(".ssh/id_ed25519"), "").unwrap();
    line(&mut s, "/attach ~/.ssh/id_ed25519");
    answer(
        &mut s,
        "attach folder ~/.ssh/id_ed25519 --json",
        json!({"refused": "Haecceity never sends this folder to a model: it is in your SSH keys folder."}),
    );
    out.push(("attach_refused", s));

    let mut s = new("complete");
    typed(&mut s, "Why does it stop here? @upl");
    answer(
        &mut s,
        "attach find upl --json",
        json!({"known": true, "more": false, "entries": [
            {"path": "docs/upload.md", "bytes": 2_400},
            {"path": "panel/src/UploadRow.tsx", "bytes": 6_200},
            {"path": "crates/tamarind-http/src/upload/", "dir": true, "files": 9},
            {"path": "crates/tamarind-cli/src/upload.rs", "bytes": 3_300},
        ]}),
    );
    out.push(("attach_complete", s));

    let mut s = new("sent");
    typed(&mut s, "Compare the two, and say if the second is right.");
    enter(&mut s);
    s.apply(&AgentEvent::Error {
        message: "320-after.png was not attached: the file was gone when it was read".into(),
    });
    s.apply(&AgentEvent::TurnStarted);
    let mut one = attached(AttachKind::Image, "panel/shots/320-before.png", 0);
    one.picture = serde_json::from_value(picture(false)).ok();
    let mut gone = attached(AttachKind::Image, "320-after.png", 0);
    gone.refused = Some("the file was gone when it was read".into());
    s.apply(&AgentEvent::Attached {
        attachments: vec![
            one,
            attached(AttachKind::File, "panel/src/UploadRow.tsx", 6_200),
            gone,
        ],
    });
    s.apply(&AgentEvent::TextDelta {
        text: "I have one picture only.".into(),
    });
    s.apply(&AgentEvent::TurnFinished {
        reason: TurnEnd::Completed,
    });
    out.push(("attach_sent", s));

    let mut s = new("blind");
    model(&mut s, "nvidia/nemotron-3-ultra");
    line(&mut s, "/attach panel/shots/320-before.png");
    typed(&mut s, "Why is the message cut off?");
    out.push(("attach_blind", s));

    let mut s = new("hostile");
    line(
        &mut s,
        "/attach https://e\u{202e}vil.test/x\u{1b}[2J</file>",
    );
    out.push(("attach_hostile", s));

    for (name, permission, path) in [
        ("attach_ask_env", "read", ".env".to_owned()),
        (
            "attach_ask_outside",
            "external_directory",
            format!("{}/notes/panel-specs/", home().display()),
        ),
    ] {
        let mut s = new(name);
        typed(&mut s, "Which of these does the panel still use?");
        enter(&mut s);
        let metadata = match permission {
            "read" => json!({}),
            _ => json!({"filepath": path, "parentDir": path}),
        };
        let mut ask = request("p1", Some(""), permission, metadata);
        ask.patterns = vec![path.clone()];
        ask.always = vec![path];
        s.apply(&AgentEvent::PermissionRequested { request: ask });
        out.push((name, s));
    }

    let mut s = new("typing");
    working(&mut s);
    typed(&mut s, "Look at 390 px as well");
    out.push(("steer_typing", s));

    let mut s = new("command");
    working(&mut s);
    typed(&mut s, "/steer Look at 390 px as well");
    out.push(("steer_command", s));

    let mut s = new("steered");
    working(&mut s);
    call(
        &mut s,
        "c2",
        "read",
        json!({"filePath": "panel/shots/320-before.png"}),
    );
    later(&mut s, Duration::from_secs(2));
    typed(
        &mut s,
        "Look at 390 px as well, and leave the buttons alone.",
    );
    ctrl_s(&mut s);
    done(&mut s, "c1", CUT, true, json!({}));
    done(&mut s, "c2", crate::attach::NOT_RUN, true, json!({}));
    s.apply(&AgentEvent::Steered {
        text: "Look at 390 px as well, and leave the buttons alone.".into(),
        cancelled: 1,
    });
    call(
        &mut s,
        "c3",
        "bash",
        json!({"command": "npm run shots -- --width 320,390"}),
    );
    typed(&mut s, "Then update the changelog.");
    enter(&mut s);
    out.push(("steer_steered", s));

    let mut s = new("picture");
    working(&mut s);
    done(&mut s, "c1", "ok", false, json!({"exit": 0}));
    call(
        &mut s,
        "c2",
        "read",
        json!({"filePath": "panel/shots/320-before.png"}),
    );
    done(
        &mut s,
        "c2",
        "a picture",
        false,
        json!({"image": picture(false)}),
    );
    out.push(("picture_row", s));

    let mut s = new("folded");
    working(&mut s);
    for i in 0..8 {
        let id = format!("r{i}");
        let path = format!("panel/shots/{i}.png");
        call(&mut s, &id, "read", json!({"filePath": path}));
        done(
            &mut s,
            &id,
            "a picture",
            false,
            json!({"image": picture(i == 7)}),
        );
    }
    out.push(("picture_folded", s));

    let mut s = new("snippets");
    line(&mut s, "/snippet");
    let row = |name: &str, does: &str, by: &str| json!({"name": name, "description": does, "made_by": by, "bytes": 9});
    let mut hidden = row("explain", "x", "person");
    hidden["hidden_by"] = json!("explain");
    answer(
        &mut s,
        "snippet ",
        json!({"snippets": [
            row("review-staged", "Review the staged changes for bugs", "person"),
            row("check-widths", "Screenshots at 320, 768 and 1280, compared", "model"),
            row("release-notes", "The notes of the next release", "person"),
            hidden,
        ]}),
    );
    out.push(("attach_snippet_list", s));

    let mut s = new("show");
    line(&mut s, "/snippet show review-staged");
    answer(
        &mut s,
        "snippet show review-staged",
        json!({"name": "review-staged", "made_by": "person", "description": "Review the staged changes for bugs",
            "text": "Review the staged changes. Bugs first, then missing tests. Do not fix anything yet.\nPay attention to: $ARGUMENTS"}),
    );
    out.push(("attach_snippet_show", s));

    let mut s = new("replace");
    replacing(&mut s);
    out.push(("attach_snippet_replace", s));

    for (name, old, text) in [
        ("attach_propose", None, WIDTHS.to_owned()),
        (
            "attach_propose_replace",
            Some(WIDTHS),
            WIDTHS.replace("768", "390, 768"),
        ),
        (
            "attach_propose_long",
            None,
            (1..40)
                .map(|i| format!("{i}. Look at it again.\n"))
                .collect(),
        ),
    ] {
        let mut s = new(name);
        s.apply(&AgentEvent::PermissionRequested {
            request: snippet_ask(old, &text),
        });
        out.push((name, s));
    }
    out
}

fn replacing(s: &mut AppState) {
    let rest = "Review the staged changes. Bugs only.";
    line(s, &format!("/snippet save review-staged {rest}"));
    answer(
        s,
        &format!("snippet save review-staged {rest}"),
        json!({"refused": "You already have /review-staged.", "exists": true}),
    );
    answer(
        s,
        "snippet show review-staged",
        json!({"name": "review-staged", "made_by": "person", "description": "",
            "text": "Review the staged changes. Bugs first, then missing tests."}),
    );
}

fn home() -> PathBuf {
    std::env::home_dir().unwrap()
}

fn frame(s: &mut AppState, w: u16, h: u16, ascii: bool) -> String {
    let look = Look {
        theme: Theme::Dark,
        depth: Depth::None,
        ascii,
        motion: Motion::Full,
        reader: false,
    };
    theme::with_look(look, || {
        for e in &mut s.entries {
            e.cache = None;
        }
        rows(&screen(s, w, h))
            .iter()
            .map(|l| format!("{}\n", l.trim_end()))
            .collect()
    })
}

#[test]
fn snapshots() {
    for (name, mut s) in states() {
        insta::assert_snapshot!(format!("{name}_80x24"), frame(&mut s, 80, 24, false));
        insta::assert_snapshot!(format!("{name}_40x24"), frame(&mut s, 40, 24, false));
        insta::assert_snapshot!(format!("{name}_60x20_ascii"), frame(&mut s, 60, 20, true));
    }
}

#[test]
fn every_state_fits_every_size_in_both_glyph_sets() {
    for (name, mut s) in states() {
        for (w, h) in [
            (120, 40),
            (80, 24),
            (60, 20),
            (40, 24),
            (100, 30),
            (24, 12),
            (200, 60),
        ] {
            for ascii in [false, true] {
                let text = frame(&mut s, w, h, ascii);
                assert!(!ascii || text.is_ascii(), "{name} {w}x{h}:\n{text}");
                assert!(!text.contains(['\u{202e}', '\u{1b}']), "{name}:\n{text}");
                for l in text.lines() {
                    assert!(l.width() <= usize::from(w), "{name} {w}x{h}: {l:?}");
                }
                // one place has the keys
                let lit = if ascii { "> " } else { "▌ " };
                let n = text.lines().filter(|l| l.starts_with(lit)).count();
                assert_eq!(n, 1, "{name} {w}x{h}:\n{text}");
            }
        }
    }
}

/// The rows of the approved frames, word for word, where the state is the same.
#[test]
fn the_rows_are_the_mocks() {
    let mut states = states();
    for (name, mock, from, n) in [
        ("attach_four", "02-attached-four", "attached", 2),
        ("attach_refused", "05-refused", "/attach", 6),
        ("attach_blind", "25-blind", "? attached", 4),
        ("steer_typing", "08-running", "… run", 4),
        ("steer_command", "24-steer-typed", "… run", 4),
        ("steer_steered", "09-steered", "run ", 4),
        ("picture_row", "10-picture-row", "picture ", 1),
        ("attach_snippet_list", "14-snippet-list", "/snippet", 8),
        ("attach_snippet_show", "15-snippet-show", "/snippet", 9),
        (
            "attach_snippet_replace",
            "16-snippet-replace",
            "? replace",
            5,
        ),
        ("attach_propose", "18-propose", "? snippet", 11),
        ("attach_ask_env", "21-ask-env", "? read", 6),
        ("attach_ask_outside", "22-ask-outside", "? list", 6),
    ] {
        let path = format!(
            "{}/../../docs/design/tui-mock/attach-{mock}-80x24.txt", // public-tree: optional
            env!("CARGO_MANIFEST_DIR")
        );
        let Ok(mock) = std::fs::read_to_string(path) else {
            continue;
        };
        let s = &mut states.iter_mut().find(|(n, _)| *n == name).unwrap().1;
        let cut = |text: &str| -> Vec<String> {
            let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
            let at = lines.iter().position(|l| l.trim_start().starts_with(from));
            let at = at.unwrap_or_else(|| panic!("{name}: no {from:?} in\n{text}"));
            lines[at..]
                .iter()
                .take(n)
                .map(|l| (*l).to_owned())
                .collect()
        };
        assert_eq!(cut(&frame(s, 80, 24, false)), cut(&mock), "{name}");
    }
}

// ---- what goes with the message ----

#[test]
fn the_message_carries_what_is_attached_once() {
    let mut s = chat("carries");
    four(&mut s);
    // twice the same is one; a file with spaces in its name too
    line(&mut s, "/attach panel");
    line(&mut s, "/attach a name with spaces.md");
    line(&mut s, "/attach drop 3");
    typed(&mut s, "Go");
    let path = |p: &str| AttachRef::Path { path: p.into() };
    assert_eq!(
        enter(&mut s),
        Some(Op::UserInput {
            text: "Go".into(),
            attachments: vec![
                path("panel/shots/320-before.png"),
                path("panel/"),
                AttachRef::Url {
                    url: "https://example.org/retry-after".into()
                },
                path("a name with spaces.md"),
            ],
        })
    );
    assert!(s.take_refs("").is_empty());
}

#[test]
fn attach_says_no_to_an_eleventh_and_to_what_is_not_there() {
    let mut s = chat("eleven");
    for i in 0..10 {
        line(&mut s, &format!("/attach https://example.org/{i}"));
    }
    line(&mut s, "/attach https://example.org/10");
    let screen = text(&mut s);
    assert!(screen.contains("at most 10 things"), "{screen}");
    assert!(screen.contains("example.org and 8 more"), "{screen}");
    line(&mut s, "/attach clear");
    line(&mut s, "/attach nothing/here.md");
    let screen = text(&mut s);
    assert!(
        screen.contains("There is nothing here by that name."),
        "{screen}"
    );
    assert!(!screen.contains("    attached "), "{screen}");
    line(&mut s, "/attach");
    assert!(text(&mut s).contains("attached nothing"));
}

#[test]
fn a_folder_is_asked_about_again_while_the_map_reads_it() {
    let mut s = chat("reading");
    line(&mut s, "/attach panel/");
    let asked = "attach folder panel/ --json";
    answer(
        &mut s,
        asked,
        json!({"path": "panel", "state": "reading", "files": 214}),
    );
    assert!(text(&mut s).contains("214 files · still being read"));
    assert_eq!(question(&mut s), None);
    later(&mut s, Duration::from_secs(1));
    answer(
        &mut s,
        asked,
        json!({"path": "panel", "state": "known", "files": 214}),
    );
    assert!(text(&mut s).contains("214 files · in the map"));
    later(&mut s, Duration::from_secs(60));
    assert_eq!(question(&mut s), None);
}

/// A typed `~` is not expanded by the engine: the reference goes beside the text.
#[test]
fn a_home_path_in_the_text_is_sent_as_a_reference() {
    std::fs::create_dir_all(home().join("Desktop")).unwrap();
    std::fs::write(home().join("Desktop/shot.png"), "x").unwrap();
    let mut s = chat("home");
    typed(&mut s, "Why is it cut off? ");
    let shot = home().join("Desktop/shot.png");
    s.handle_paste(&format!("'{}'", shot.display()));
    assert_eq!(editor(&s), "Why is it cut off? @~/Desktop/shot.png ");
    let Some(Op::UserInput { attachments, .. }) = enter(&mut s) else {
        panic!("not sent");
    };
    let path = "~/Desktop/shot.png".into();
    assert_eq!(attachments, [AttachRef::Path { path }]);
}

#[test]
fn a_paste_that_is_no_path_or_stands_in_a_command_stays_text() {
    let mut s = chat("paste");
    s.handle_paste("panel");
    assert_eq!(editor(&s), "panel");
    s.handle_paste("docs/PANEL.md");
    assert_eq!(editor(&s), "paneldocs/PANEL.md");
    let mut s = chat("paste");
    typed(&mut s, "/attach ");
    s.handle_paste("docs/PANEL.md");
    assert_eq!(editor(&s), "/attach docs/PANEL.md");
    // `@` cannot say a name with a space: it is attached instead
    let mut s = chat("paste");
    s.handle_paste("a\\ name\\ with\\ spaces.md");
    assert_eq!(editor(&s), "");
    assert!(text(&mut s).contains("attached a name with spaces.md"));
}

// ---- the completion ----

#[test]
fn tab_completes_a_path_and_enter_ends_the_word() {
    let (_, mut s) = states()
        .into_iter()
        .find(|(n, _)| *n == "attach_complete")
        .unwrap();
    text(&mut s);
    s.handle_key(key(KeyCode::Up));
    s.handle_key(key(KeyCode::Up));
    text(&mut s);
    // a folder goes on inside itself
    assert_eq!(s.handle_key(key(KeyCode::Tab)), None);
    assert_eq!(
        editor(&s),
        "Why does it stop here? @crates/tamarind-http/src/upload/"
    );
    assert_eq!(
        question(&mut s).as_deref(),
        Some("attach find crates/tamarind-http/src/upload/ --json")
    );

    let (_, mut s) = states()
        .into_iter()
        .find(|(n, _)| *n == "attach_complete")
        .unwrap();
    text(&mut s);
    assert_eq!(enter(&mut s), None);
    assert_eq!(editor(&s), "Why does it stop here? @docs/upload.md ");
    assert!(!text(&mut s).contains("enter attaches"));

    // Esc closes it, and Enter sends again
    let (_, mut s) = states()
        .into_iter()
        .find(|(n, _)| *n == "attach_complete")
        .unwrap();
    text(&mut s);
    assert_eq!(s.handle_key(key(KeyCode::Esc)), None);
    assert!(!text(&mut s).contains("enter attaches"));
    assert!(matches!(enter(&mut s), Some(Op::UserInput { .. })));
}

#[test]
fn the_completion_asks_again_while_the_engine_looks_and_leaves_agents_alone() {
    let mut s = chat("looks");
    typed(&mut s, "@scout");
    assert_eq!(question(&mut s), None);
    let mut s = chat("looks");
    typed(&mut s, "@pan");
    answer(
        &mut s,
        "attach find pan --json",
        json!({"entries": [], "looking": true}),
    );
    assert!(text(&mut s).contains("Looking…"));
    assert_eq!(question(&mut s), None);
    later(&mut s, Duration::from_millis(200));
    answer(
        &mut s,
        "attach find pan --json",
        json!({"entries": [{"path": "panel/", "dir": true, "files": 2}]}),
    );
    assert!(text(&mut s).contains("▌ @panel/"));
    assert_eq!(question(&mut s), None);
}

/// The finder answers for the project, and `@` is read from the working folder.
#[test]
fn a_result_is_named_from_the_working_folder() {
    let mut s = chat("root");
    let root = s.subagent_dir.clone().unwrap();
    s.subagent_dir = Some(root.join("panel"));
    typed(&mut s, "@x");
    answer(
        &mut s,
        "attach find x --json",
        json!({"root": root, "entries": [
        {"path": "panel/src/x.tsx", "bytes": 1}, {"path": "docs/x.md", "bytes": 1}]}),
    );
    let screen = text(&mut s);
    assert!(
        screen.contains("@src/x.tsx") && screen.contains("@../docs/x.md"),
        "{screen}"
    );
}

// ---- steer ----

#[test]
fn a_steer_that_comes_after_the_turn_is_the_next_message() {
    let mut s = chat("late");
    working(&mut s);
    typed(&mut s, "first");
    enter(&mut s);
    typed(&mut s, "now");
    assert!(matches!(ctrl_s(&mut s), Some(Op::Steer { .. })));
    s.apply(&AgentEvent::TurnFinished {
        reason: TurnEnd::Completed,
    });
    s.apply(&AgentEvent::TurnStarted);
    let screen = text(&mut s);
    assert!(screen.contains("The turn had just ended"), "{screen}");
    let at = |t: &str| screen.find(t).unwrap_or_else(|| panic!("{t}: {screen}"));
    assert!(at("  now ") < at("next     first"), "{screen}");
}

#[test]
fn a_steer_closes_the_asks_of_the_step_it_cut() {
    let mut s = chat("asks");
    working(&mut s);
    s.apply(&AgentEvent::PermissionRequested {
        request: request("p1", Some("c1"), "bash", json!({"command": "npm install"})),
    });
    typed(&mut s, "Do not install anything");
    text(&mut s);
    assert!(matches!(ctrl_s(&mut s), Some(Op::Steer { .. })));
    s.apply(&AgentEvent::Steered {
        text: "Do not install anything".into(),
        cancelled: 1,
    });
    assert!(s.front_request().is_none());
    assert!(text(&mut s).contains("steered  Do not install anything"));
}

#[test]
fn a_refused_steer_gives_the_text_back() {
    let mut s = chat("norefuse");
    working(&mut s);
    typed(&mut s, "now");
    ctrl_s(&mut s);
    s.apply(&AgentEvent::Error {
        message: crate::attach::STEER_REFUSED.into(),
    });
    assert_eq!(editor(&s), "now");
    // and what was typed since is kept
    ctrl_s(&mut s);
    typed(&mut s, "more");
    s.apply(&AgentEvent::Error {
        message: crate::attach::STEER_REFUSED.into(),
    });
    assert_eq!(editor(&s), "now\nmore");
}

#[test]
fn the_steer_key_can_be_moved_and_the_hint_names_it() {
    let mut config = TuiConfig::default();
    config.keybinds.insert("input_steer".into(), "f6".into());
    let mut s = AppState::new(config);
    s.apply(&AgentEvent::TurnStarted);
    assert!(text(&mut s).contains("f6 steers"));
    typed(&mut s, "x");
    assert!(matches!(
        s.handle_key(key(KeyCode::F(6))),
        Some(Op::Steer { .. })
    ));
}

/// A steer in a stored chat is no turn start, and shows the person's words and what they attached.
#[test]
fn a_stored_steer_and_its_attachments_are_drawn() {
    let mut s = chat("stored");
    s.restore(&[
        Message::user("Fix it."),
        Message::User {
            content: format!(
                "<system-reminder>The person interrupted this turn.</system-reminder>\n\nLook at 390\n\n{}\n\n<file>x</file>",
                hae_protocol::text::ATTACHED_HEAD
            ),
            attachments: vec![attached(AttachKind::File, "docs/PANEL.md", 2_100)],
            steer: true,
            typed: None,
        },
    ]);
    let screen = text(&mut s);
    assert!(screen.contains("steered  Look at 390"), "{screen}");
    assert!(screen.contains("file     docs/PANEL.md"), "{screen}");
    assert!(
        !screen.contains("interrupted this turn") && !screen.contains("<file>"),
        "{screen}"
    );
    assert_eq!(s.turn_of(), Some((1, 1)));
}

// ---- snippets ----

#[test]
fn a_snippet_chosen_in_the_palette_fills_the_editor() {
    let mut s = chat("fill");
    s.set_commands(vec![CommandInfo {
        snippet: true,
        ..command("review-staged", "Review", true, false)
    }]);
    typed(&mut s, "/rev");
    assert!(text(&mut s).contains("snippets"));
    assert_eq!(enter(&mut s), None);
    let reply = json!({"name": "review-staged", "text": "Look at $ARGUMENTS\nand stop."});
    answer(&mut s, "snippet show review-staged", reply);
    // the caret stands where the words go
    typed(&mut s, "retry");
    assert_eq!(editor(&s), "Look at retry\nand stop.");
    assert!(text(&mut s).contains("change it, then send."));
    // a text that spells a command is never one Enter away from running
    let mut s = chat("fill");
    s.set_commands(vec![CommandInfo {
        snippet: true,
        ..command("review-staged", "Review", true, false)
    }]);
    typed(&mut s, "/rev");
    text(&mut s); // the popup's keys act on what was drawn
    enter(&mut s);
    let reply = json!({"name": "review-staged", "text": "\n/config set x y"});
    answer(&mut s, "snippet show review-staged", reply);
    assert_eq!(editor(&s), "/review-staged ");
    // the whole name with words is sent at once
    let mut s = chat("fill");
    s.set_commands(vec![CommandInfo {
        snippet: true,
        ..command("review-staged", "Review", true, false)
    }]);
    typed(&mut s, "/review-staged retry");
    assert!(matches!(enter(&mut s), Some(Op::RunCommand { .. })));
}

#[test]
fn a_snippet_is_replaced_and_deleted_only_after_a_second_enter() {
    let mut s = chat("second");
    replacing(&mut s);
    // the same Enter, held
    assert_eq!(enter(&mut s), None);
    assert_eq!(question(&mut s), None);
    later(&mut s, Duration::from_secs(1));
    enter(&mut s);
    assert_eq!(
        question(&mut s).as_deref(),
        Some("snippet save review-staged --replace Review the staged changes. Bugs only.")
    );

    let mut s = chat("second");
    replacing(&mut s);
    s.handle_key(key(KeyCode::Esc));
    assert!(text(&mut s).contains("Kept /review-staged as it was."));
    assert_eq!(question(&mut s), None);

    line(&mut s, "/snippet delete review-staged");
    assert!(text(&mut s).contains("enter again deletes /review-staged"));
    assert_eq!(question(&mut s), None);
    enter(&mut s);
    assert_eq!(
        question(&mut s).as_deref(),
        Some("snippet delete review-staged")
    );
}

#[test]
fn the_command_list_is_read_again_after_a_snippet_is_saved() {
    let reads = Arc::new(Mutex::new(0));
    let mut s = chat("reread");
    let count = reads.clone();
    s.set_command_source(Box::new(move || {
        *count.lock().unwrap() += 1;
        Vec::new()
    }));
    line(&mut s, "/snippet save a b");
    assert_eq!(question(&mut s).as_deref(), Some("snippet save a b"));
    reply(
        &mut s,
        "snippet",
        "Saved as /a.",
        false,
        json!({"saved": "a"}),
    );
    assert_eq!(*reads.lock().unwrap(), 2);
    call(&mut s, "c1", "snippet", json!({}));
    done(
        &mut s,
        "c1",
        "Saved as /b.",
        false,
        json!({"snippet": "b", "saved": true}),
    );
    assert_eq!(*reads.lock().unwrap(), 3);
}

/// A refused text can be a key: the transcript does not keep it.
#[test]
fn a_refused_snippet_text_is_not_written_into_the_transcript() {
    let mut s = chat("key");
    line(&mut s, "/snippet save deploy nvapi-EXAMPLE");
    let asked = question(&mut s).unwrap();
    let why = "The text holds something that looks like a key. Not saved.";
    reply(&mut s, &asked, why, false, json!({"refused": why}));
    let screen = text(&mut s);
    assert!(
        screen.contains("not saved") && !screen.contains("nvapi"),
        "{screen}"
    );
}

/// The mock's picture facts come from the reference; its bytes are not kept on the row.
#[test]
fn a_picture_row_keeps_no_bytes() {
    let mut data = picture(false);
    data["data"] = json!("AAAA");
    let picture: Picture = crate::attach::picture_of(&json!({"image": data})).unwrap();
    assert_eq!(picture.data, None);
}

/// AT8: an MCP tool's picture has no file: its name is the tool's title.
#[test]
fn a_picture_of_any_tool_has_its_row() {
    let mut s = chat("mcp");
    working(&mut s);
    call(&mut s, "m1", "browser_shot", json!({"url": "/"}));
    s.apply(&AgentEvent::ToolCallFinished {
        call_id: "m1".into(),
        title: "shot\u{202e}".into(),
        output: "[picture: 640x1040, image/png, 116000 bytes]".into(),
        is_error: false,
        metadata: json!({"image": picture(true)}),
    });
    let text = text(&mut s);
    let row = text.lines().find(|l| l.contains("picture  ")).unwrap();
    assert!(row.contains("shot\\u{202e}"), "{text}");
    assert!(!row.contains("browser_shot"), "{text}");
    assert!(row.contains("640×1040 · 116 KB"), "{text}");
    assert!(text.contains("no longer has this picture."), "{text}");
    assert!(!text.contains("Attach it again"), "{text}");
}
