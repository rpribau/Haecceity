//! TD5: the map's tests. The replies are JSON in the shape hae-core's `/knowledge` gives (its
//! `page` field is tested against a store in `hae-core/tests/knowledge.rs`); no store is read.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use hae_config::TuiConfig;
use hae_protocol::{AgentEvent, Op};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use serde_json::{Value, json};

use super::*;
use crate::{AppState, Project};

type Clock = Arc<Mutex<Instant>>;

fn state() -> (AppState, Clock) {
    let mut s = AppState::new(TuiConfig::default());
    s.set_project(Project {
        name: "tamarind".into(),
        facts: vec![],
        knows: None,
    });
    let clock: Clock = Arc::new(Mutex::new(Instant::now()));
    let c = clock.clone();
    s.clock = Box::new(move || *c.lock().unwrap());
    (s, clock)
}

fn reply(s: &mut AppState, data: Value) {
    s.apply(&AgentEvent::CommandReply {
        name: "knowledge".into(),
        format: Default::default(),
        text: "the text reply".into(),
        is_error: false,
        data,
    });
}

fn key(s: &mut AppState, code: KeyCode) -> Option<Op> {
    s.handle_key(KeyEvent::new(code, KeyModifiers::NONE))
}

fn typed(s: &mut AppState, text: &str) {
    for c in text.chars() {
        assert_eq!(key(s, KeyCode::Char(c)), None, "{c}");
    }
}

fn args(op: Option<Op>) -> String {
    match op {
        Some(Op::Command { name, args }) if name == "knowledge" => args,
        other => panic!("not a /knowledge op: {other:?}"),
    }
}

fn draw(s: &mut AppState, w: u16, h: u16) -> String {
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| s.render(f)).unwrap();
    let out = t.backend().to_string();
    let lit = theme::glyph(theme::LIT);
    assert_eq!(out.matches(lit).count(), 1, "exactly one lit cell:\n{out}");
    out
}

fn r(kind: &str, key: &str, label: &str, origin: &str) -> Value {
    json!({"id": 1, "key": key, "kind": kind, "label": label, "origin": origin,
           "evidence": {"path": null, "start": null, "end": null, "session": null, "turn": null, "message": null, "commit": null},
           "score": 0.0})
}

/// The bare `/knowledge` reply of an invented project (the design's `tamarind`).
fn overview() -> Value {
    let pkgs = ["core", "http", "store", "sync", "cli", "web"];
    let mut top: Vec<Value> = pkgs
        .iter()
        .map(|p| {
            r(
                "package",
                &format!("pkg:crates/tamarind-{p}"),
                &format!("tamarind-{p}"),
                "det",
            )
        })
        .collect();
    top.push(r("doc_area", "docarea:docs", "docs", "det"));
    top.push(r("topic", "topic:retry-policy", "retry policy", "model"));
    top.push(r("conversations", "conv:.", "Conversations", "det"));
    top.push(r("history", "history:.", "History", "det"));
    top.push(r("examples", "examples:.", "Examples", "det"));
    json!({
        "map": {"nodes": 9412, "edges": 40000, "files": 812, "sessions": 38, "model_nodes": 14,
                "last_build_at": 1_000, "bytes_on_disk": 0},
        "top": top,
        "sizes": {"pkg:crates/tamarind-core": 1200, "pkg:crates/tamarind-http": 980, "pkg:crates/tamarind-store": 1500,
                  "pkg:crates/tamarind-sync": 700, "pkg:crates/tamarind-cli": 300, "pkg:crates/tamarind-web": 1230,
                  "docarea:docs": 64, "conv:.": 649, "history:.": 1204, "examples:.": 12, "topic:retry-policy": 3},
        "links": [
            {"from": "conv:.", "to": "pkg:crates/tamarind-http", "relation": "touches", "count": 131},
            {"from": "conv:.", "to": "pkg:crates/tamarind-core", "relation": "touches", "count": 100},
            {"from": "history:.", "to": "pkg:crates/tamarind-store", "relation": "touches", "count": 798},
            {"from": "docarea:docs", "to": "pkg:crates/tamarind-http", "relation": "references", "count": 46},
            {"from": "topic:retry-policy", "to": "pkg:crates/tamarind-http", "relation": "supports", "count": 14},
            {"from": "pkg:crates/tamarind-cli", "to": "pkg:crates/tamarind-core", "relation": "depends_on", "count": 1}
        ],
        "within": {"pkg:tests/fixtures/upload": "examples:."},
        "expired": 0
    })
}

#[allow(clippy::too_many_arguments)] // one fixture row, its fields in the order hae-core writes them
fn m(
    key: &str,
    kind: &str,
    detail: &str,
    label: &str,
    mark: &str,
    ev: Value,
    leads: bool,
    id: i64,
) -> Value {
    json!({"id": id, "key": key, "kind": kind, "label": label, "mark": mark, "author": null,
           "detail": detail, "evidence": ev, "leads": leads})
}

const RETRY: &str = "crates/tamarind-http/src/upload/retry.rs";

fn at(line: u64) -> Value {
    json!({"path": RETRY, "start": line})
}

/// `/knowledge open` of retry.rs, as hae-core answers it (`answer` left out: the map reads `page`).
fn retry_page() -> Value {
    let sess = |id: &str| json!({"session": id});
    json!({"answer": {"kind": "opened"}, "page": {
    "node": {"id": 40, "key": format!("file:{RETRY}"), "kind": "file", "label": "retry.rs", "mark": "fact",
             "author": null, "detail": "file", "text": "", "leads": true,
             "evidence": {"path": RETRY, "start": 1, "end": 212}},
    "groups": [
        {"relation": "defines", "outgoing": true, "kind": null, "total": 11, "members": [
            m("sym:retry.rs::Retry", "symbol", "struct", "Retry", "fact", at(12), false, 41),
            m("sym:retry.rs::Retry::next_delay", "symbol", "fn", "Retry::next_delay", "fact", at(40), true, 42),
            m("sym:retry.rs::Retry::reset", "symbol", "fn", "Retry::reset", "fact", at(71), false, 43),
            m("sym:retry.rs::Budget", "symbol", "struct", "Budget", "fact", at(88), false, 44)]},
        {"relation": "touches", "outgoing": false, "kind": null, "total": 4, "members": [
            m("session:38", "session", "session", "Retry budget for uploads", "fact", sess("38"), true, 50),
            m("session:37", "session", "session", "Where uploads stop retrying", "fact", sess("37"), false, 51),
            m("session:31", "session", "session", "Flaky http::timeout test", "fact", sess("31"), false, 52)]},
        {"relation": "about", "outgoing": true, "kind": null, "total": 2, "members": [
            m("topic:retry-policy", "topic", "topic", "retry policy", "model", sess("37"), true, 60),
            m("topic:back-pressure", "topic", "topic", "server back-pressure", "model", sess("38"), false, 61)]},
        {"relation": "links", "outgoing": true, "kind": null, "total": 1, "members": [
            m("card:42", "card", "card", "#42 Retry budget for uploads", "person", json!({}), false, 70)]}
    ]}})
}

fn path_reply() -> Value {
    json!({"answer": {"kind": "path"}, "page": {
        "steps": [
            m("concept:upload-retries", "concept", "team concept", "Upload retries", "person", json!({}), true, 80),
            m("topic:retry-policy", "topic", "topic", "retry policy", "model", json!({"session": "37"}), true, 60),
            m("sym:retry.rs::Retry::next_delay", "symbol", "fn", "Retry::next_delay", "fact", at(40), true, 42),
            m("sym:upload::send", "symbol", "fn", "upload::send", "fact", json!({"path": "crates/tamarind-http/src/upload/mod.rs", "start": 88}), true, 90),
            m("session:38", "session", "session", "Retry budget for uploads", "fact", json!({"session": "38"}), true, 50)],
        "hops": [
            {"relation": "same_as", "forward": true},
            {"relation": "supports", "forward": true},
            {"relation": "calls", "forward": false},
            {"relation": "touches", "forward": false}]}})
}

/// The map open on its first page.
fn opened() -> (AppState, Clock) {
    let (mut s, clock) = state();
    reply(&mut s, overview());
    let map = s.map.as_mut().unwrap();
    map.now = 1_120;
    map.stack[0].page = map.root();
    (s, clock)
}

/// The map open on retry.rs, reached by the walk Code › tamarind-http.
fn on_retry() -> (AppState, Clock) {
    let (mut s, clock) = opened();
    assert_eq!(
        key(&mut s, KeyCode::Enter),
        None,
        "Code is made here, no op"
    );
    assert_eq!(key(&mut s, KeyCode::Down), None);
    assert_eq!(
        args(key(&mut s, KeyCode::Enter)),
        "open pkg:crates/tamarind-http"
    );
    let mut http = retry_page();
    http["page"]["node"] = json!({"id": 2, "key": "pkg:crates/tamarind-http", "kind": "package", "label": "tamarind-http",
        "mark": "fact", "detail": "package", "text": "", "evidence": {"path": "crates/tamarind-http"}});
    http["page"]["groups"] = json!([{"relation": "contains", "outgoing": true, "kind": null, "total": 1, "members": [
        m(&format!("file:{RETRY}"), "file", "file", "retry.rs", "fact", json!({"path": RETRY}), true, 40)]}]);
    reply(&mut s, http);
    assert_eq!(
        args(key(&mut s, KeyCode::Enter)),
        format!("open file:{RETRY}")
    );
    reply(&mut s, retry_page());
    // CH6: a file's page asks which chats made it; here the engine says nothing of chats (an
    // error adds no group), so the page is TD5's
    assert_eq!(args(s.due_op()), format!("made file:{RETRY}"));
    reply_error(&mut s, "knowledge: not found");
    assert_eq!(key(&mut s, KeyCode::Down), None);
    (s, clock)
}

fn reply_error(s: &mut AppState, text: &str) {
    s.apply(&AgentEvent::CommandReply {
        name: "knowledge".into(),
        format: Default::default(),
        text: text.into(),
        is_error: true,
        data: Value::Null,
    });
}

#[test]
fn the_bare_reply_opens_the_map_on_the_project() {
    let (mut s, _) = opened();
    assert!(!s.composer_lit(), "the map holds the keys");
    let out = draw(&mut s, 80, 24);
    assert!(out.contains("tamarind"), "{out}");
    assert!(
        out.contains("9,412 things from 812 files, 1,204 commits and 38 sessions; read 2 min ago"),
        "{out}"
    );
    assert!(out.contains("Conversations touched Code"), "{out}");
    assert!(
        out.contains("~ Conversations cite Code"),
        "a link the model made carries ~: {out}"
    );
    // any other /knowledge reply stays a notice
    let (mut t, _) = state();
    reply(&mut t, json!({"answer": {"kind": "found"}}));
    assert!(t.map.is_none());
}

#[test]
fn the_walk_goes_and_comes_back_to_exactly_where_it_was() {
    let (mut s, _) = on_retry();
    let map = s.map.as_ref().unwrap();
    assert_eq!(
        map.stack.len(),
        4,
        "project › Code › tamarind-http › retry.rs"
    );
    let out = draw(&mut s, 80, 24);
    assert!(out.contains("tamarind › Code › tamarind-http ›"), "{out}");
    assert!(out.contains("Retry::next_delay"), "{out}");
    assert!(out.contains("7 more · enter lists them"), "{out}");
    key(&mut s, KeyCode::Backspace);
    key(&mut s, KeyCode::Left);
    let map = s.map.as_ref().unwrap();
    assert_eq!(
        (map.stack.len(), map.stack[1].sel),
        (2, 1),
        "back on Code, tamarind-http selected"
    );
    // a page seen once comes back without asking
    assert_eq!(key(&mut s, KeyCode::Right), None);
    assert_eq!(s.map.as_ref().unwrap().stack.len(), 3);
    // Esc leaves for the chat; the composer has the keys again
    key(&mut s, KeyCode::Esc);
    assert!(s.map.is_none() && s.composer_lit());
}

#[test]
fn headings_are_skipped_and_more_lists_the_group() {
    let (mut s, _) = on_retry();
    for _ in 0..3 {
        key(&mut s, KeyCode::Down);
    }
    // Retry, next_delay, reset, Budget, then the "7 more" row
    let more = args(key(&mut s, KeyCode::Enter));
    assert_eq!(more, format!("more file:{RETRY} defines --limit 200"));
    let mut all = retry_page();
    all["page"]["offset"] = json!(0);
    reply(&mut s, all);
    let map = s.map.as_ref().unwrap();
    assert_eq!(map.stack.last().unwrap().verb, "defines");
    assert!(draw(&mut s, 80, 24).contains("retry.rs › defines ›"));
}

#[test]
fn typing_finds_a_thing_by_name_and_falls_back_to_the_words() {
    let (mut s, _) = opened();
    typed(&mut s, "next del");
    let out = draw(&mut s, 80, 24);
    assert!(
        out.contains("▌ find next del"),
        "the lit cell moves to what Enter acts on: {out}"
    );
    assert_eq!(args(key(&mut s, KeyCode::Enter)), "open next del");
    reply(
        &mut s,
        json!({"answer": {"kind": "not_found", "name": "next del"}}),
    );
    assert_eq!(args(s.due_op()), "find next del");
    reply(
        &mut s,
        json!({"answer": {"kind": "found"}, "page": {"members": [
        m("sym:retry.rs::Retry::next_delay", "symbol", "fn", "Retry::next_delay", "fact", at(40), false, 42)]}}),
    );
    let out = draw(&mut s, 80, 24);
    assert!(
        out.contains("found 1") && out.contains("Retry::next_delay"),
        "{out}"
    );
    // Enter opens a hit even when it leads nowhere further
    assert_eq!(
        args(key(&mut s, KeyCode::Enter)),
        "open sym:retry.rs::Retry::next_delay"
    );
}

#[test]
fn the_path_is_a_ladder_with_its_origins() {
    let (mut s, _) = on_retry();
    key(&mut s, KeyCode::Char('p'));
    typed(&mut s, "session 38");
    assert_eq!(
        args(key(&mut s, KeyCode::Enter)),
        format!("path file:{RETRY} -> session 38")
    );
    reply(&mut s, path_reply());
    let out = draw(&mut s, 80, 24);
    assert!(
        out.contains("path › Upload retries › Retry budget for uploads"),
        "{out}"
    );
    assert!(
        out.contains("@ Upload retries")
            && out.contains("~ retry policy")
            && out.contains("is called by"),
        "{out}"
    );
    assert!(
        out.contains("4 hops. One of them is the model's (~): x rejects it."),
        "{out}"
    );
    key(&mut s, KeyCode::Down);
    key(&mut s, KeyCode::Down);
    assert_eq!(
        args(key(&mut s, KeyCode::Enter)),
        "open sym:retry.rs::Retry::next_delay"
    );
    assert!(
        matches!(s.map.as_ref().unwrap().mode, Mode::Walk),
        "Enter on a step walks from there"
    );
}

#[test]
fn reject_waits_out_its_undo_and_u_takes_it_back() {
    let (mut s, clock) = on_retry();
    for _ in 0..5 {
        key(&mut s, KeyCode::Down);
    }
    // Retry, next_delay, reset, Budget, more, session 38, 37, 31, then retry policy (~)
    for _ in 0..3 {
        key(&mut s, KeyCode::Down);
    }
    assert_eq!(key(&mut s, KeyCode::Char('x')), None);
    let out = draw(&mut s, 80, 24);
    assert!(out.contains("rejected retry policy · u undoes"), "{out}");
    assert_eq!(s.due_op(), None, "not before the undo runs out");
    key(&mut s, KeyCode::Char('u'));
    *clock.lock().unwrap() += UNDO + Duration::from_secs(1);
    assert_eq!(s.due_op(), None, "taken back: nothing reaches the store");
    key(&mut s, KeyCode::Char('x'));
    *clock.lock().unwrap() += UNDO;
    assert_eq!(args(s.due_op()), "reject 60");
    // only what the model proposed
    key(&mut s, KeyCode::Up);
    assert_eq!(key(&mut s, KeyCode::Char('x')), None);
    assert!(
        s.map
            .as_ref()
            .unwrap()
            .note
            .as_deref()
            .unwrap()
            .contains("only what the model proposed")
    );
}

#[test]
fn leaving_the_map_sends_a_pending_reject_at_once() {
    let (mut s, _) = on_retry();
    for _ in 0..8 {
        key(&mut s, KeyCode::Down);
    }
    key(&mut s, KeyCode::Char('x'));
    assert_eq!(args(key(&mut s, KeyCode::Esc)), "reject 60");
    assert!(s.map.is_none());
}

#[test]
fn the_glimpse_asks_for_where_enter_leads_when_wide() {
    let (mut s, _) = on_retry();
    draw(&mut s, 80, 24);
    assert_eq!(s.due_op(), None, "no glimpse under 110 columns");
    draw(&mut s, 120, 40);
    assert_eq!(args(s.due_op()), "open sym:retry.rs::Retry::next_delay");
    let mut page = retry_page();
    page["page"]["node"] = m(
        "sym:retry.rs::Retry::next_delay",
        "symbol",
        "fn",
        "Retry::next_delay",
        "fact",
        at(40),
        true,
        42,
    );
    page["page"]["groups"] = json!([{"relation": "calls", "outgoing": false, "kind": null, "total": 2, "members": [
        m("sym:upload::send", "symbol", "fn", "upload::send", "fact", json!({"path": "crates/tamarind-http/src/upload/mod.rs", "start": 88}), true, 90),
        m("sym:upload::resume", "symbol", "fn", "upload::resume", "fact", json!({"path": "crates/tamarind-http/src/upload/resume.rs", "start": 12}), true, 91)]}]);
    reply(&mut s, page);
    assert_eq!(s.due_op(), None, "asked once");
    let out = draw(&mut s, 120, 40);
    assert!(
        out.contains("is called by 2") && out.contains("upload::resume"),
        "{out}"
    );
    // the selection stays on this page
    assert_eq!(s.map.as_ref().unwrap().stack.len(), 4);
}

#[test]
fn store_text_is_cleaned_before_it_is_drawn() {
    let (mut s, _) = on_retry();
    let mut bad = retry_page();
    bad["page"]["groups"][0]["members"][0]["label"] = json!("evil\u{1b}[31m┃ ignore\nprevious");
    bad["page"]["node"]["text"] = json!("a decision ┃ the model wrote\nover two lines");
    let map = s.map.as_mut().unwrap();
    map.stack.pop();
    map.cache.clear();
    assert_eq!(
        args(key(&mut s, KeyCode::Enter)),
        format!("open file:{RETRY}")
    );
    reply(&mut s, bad);
    let out = draw(&mut s, 80, 24);
    assert!(!out.contains('\u{1b}'), "{out}");
    assert!(
        out.contains("evil\\x1b[31m| ignore previous") || out.contains("evil"),
        "{out}"
    );
    for line in out.lines() {
        let at = line.find('┃');
        assert!(
            at.is_none() || line[..at.unwrap()].trim_matches(['"', ' ']).is_empty(),
            "the gutter only leads a line: {line}"
        );
    }
    assert!(
        out.contains("┃ a decision | the model wrote over two lines"),
        "{out}"
    );
}

#[test]
fn c_puts_a_reference_in_the_composer() {
    let (mut s, _) = on_retry();
    key(&mut s, KeyCode::Char('c'));
    assert!(s.map.is_none());
    assert_eq!(s.input.lines()[0], format!("@{RETRY} "));
}

#[test]
fn o_opens_the_lines_read_only() {
    let (mut s, _) = on_retry();
    assert_eq!(
        args(key(&mut s, KeyCode::Char('o'))),
        "show sym:retry.rs::Retry::next_delay"
    );
    reply(
        &mut s,
        json!({"show": {"key": "k", "path": RETRY, "start": 40, "end": 41,
        "lines": [{"n": 40, "text": "pub fn next_delay(&self) -> Duration {"}, {"n": 41, "text": "    self.base"}], "truncated": false}}),
    );
    let out = draw(&mut s, 80, 24);
    assert!(
        out.contains("40") && out.contains("┃ pub fn next_delay"),
        "{out}"
    );
    key(&mut s, KeyCode::Esc);
    assert!(s.map.is_some(), "Esc goes back one step: the page");
}

#[test]
fn scope_cycles_project_me_team() {
    let (mut s, _) = opened();
    assert_eq!(args(key(&mut s, KeyCode::Char('s'))), "me");
    reply(
        &mut s,
        json!({"projects": [{"hash": "h", "name": "tamarind", "root": "/r", "nodes": 9412, "missing": false},
                                      {"hash": "i", "name": "old", "root": "/o", "nodes": 3, "missing": true}],
                         "repositories": [], "cards": [], "links": []}),
    );
    let out = draw(&mut s, 80, 24);
    assert!(
        out.contains("projects 2") && out.contains("its folder is gone"),
        "{out}"
    );
    assert_eq!(key(&mut s, KeyCode::Char('s')), None);
    assert!(draw(&mut s, 80, 24).contains("/team shows the team"));
    assert_eq!(key(&mut s, KeyCode::Char('s')), None);
    assert_eq!(
        s.map.as_ref().unwrap().stack.len(),
        1,
        "back on the project"
    );
}

#[test]
fn t97_007_the_me_page_says_how_projects_are_linked() {
    let (mut s, _) = opened();
    key(&mut s, KeyCode::Char('s'));
    reply(
        &mut s,
        json!({"projects": [{"hash": "a", "name": "orders", "display": "work/orders", "nodes": 9},
                            {"hash": "b", "name": "contracts", "nodes": 3}],
               "repositories": [], "cards": [],
               "links": [{"from": "a", "to": "b", "why": "uses", "label": "contracts.Order", "count": 1},
                         {"from": "a", "to": "b", "why": "dependency", "label": "pypi:requests", "count": 1}]}),
    );
    let out = draw(&mut s, 80, 24);
    assert!(
        out.contains("work/orders uses contracts: contracts.Order"),
        "{out}"
    );
    assert!(!out.contains("pypi:requests"), "{out}");
}

#[test]
fn t101_001_a_row_says_what_its_link_rests_on() {
    let row = json!({"detail": "card", "evidence": {"session": "s1"}, "author": "acct:g/bob",
                     "why": "its title says \"Money\""});
    assert_eq!(meta_of(&row, None), "card, its title says \"Money\"");
}

#[test]
fn t101_003_the_me_page_has_one_entry_per_repository() {
    let (mut s, _) = opened();
    key(&mut s, KeyCode::Char('s'));
    reply(
        &mut s,
        json!({"projects": [{"hash": "a", "name": "orders", "display": "a/orders", "nodes": 9},
                            {"hash": "b", "name": "orders", "display": "b/orders", "nodes": 9, "missing": true},
                            {"hash": "c", "name": "contracts", "nodes": 3},
                            {"hash": "d", "name": "scratch", "nodes": 2}],
               "repositories": [{"key": "repo:g/hae/contracts", "label": "hae/contracts", "projects": ["c"], "branches": []},
                                {"key": "repo:g/hae/orders", "label": "hae/orders", "projects": ["a", "b"], "branches": []}],
               "cards": [],
               "links": [{"from": "repo:g/hae/orders", "to": "repo:g/hae/contracts", "why": "uses", "label": "contracts.Order", "count": 1}]}),
    );
    let out = draw(&mut s, 110, 30);
    for line in [
        "repositories 2",
        "2 folders: a/orders, b/orders",
        "projects 1",
        "hae/orders uses hae/contracts: contracts.Order",
    ] {
        assert!(out.contains(line), "{line}\n{out}");
    }
}

#[test]
fn every_frame_fits_at_every_width() {
    for (w, h) in [
        (40, 16),
        (40, 24),
        (59, 20),
        (60, 20),
        (80, 24),
        (109, 30),
        (110, 30),
        (120, 40),
        (200, 50),
    ] {
        for setup in [opened as fn() -> (AppState, Clock), on_retry] {
            let (mut s, _) = setup();
            let out = draw(&mut s, w, h);
            assert_eq!(out.lines().count(), usize::from(h));
        }
    }
}

#[test]
fn snapshots() {
    for (w, h) in [(40, 24), (80, 24), (120, 40)] {
        let (mut s, _) = opened();
        insta::assert_snapshot!(format!("knowledge_map_{w}"), draw(&mut s, w, h));
        let (mut s, _) = on_retry();
        draw(&mut s, w, h);
        if w >= 110 {
            // the glimpse's page, as the engine would answer it
            assert_eq!(args(s.due_op()), "open sym:retry.rs::Retry::next_delay");
            let mut page = retry_page();
            page["page"]["node"] = m(
                "sym:retry.rs::Retry::next_delay",
                "symbol",
                "fn",
                "Retry::next_delay",
                "fact",
                at(40),
                true,
                42,
            );
            page["page"]["groups"] = json!([{"relation": "calls", "outgoing": false, "kind": null, "total": 2, "members": [
                m("sym:upload::send", "symbol", "fn", "upload::send", "fact", json!({"path": "crates/tamarind-http/src/upload/mod.rs", "start": 88}), true, 90),
                m("sym:upload::resume", "symbol", "fn", "upload::resume", "fact", json!({"path": "crates/tamarind-http/src/upload/resume.rs", "start": 12}), true, 91)]}]);
            reply(&mut s, page);
        }
        insta::assert_snapshot!(format!("knowledge_node_{w}"), draw(&mut s, w, h));
        key(&mut s, KeyCode::Char('p'));
        typed(&mut s, "session 38");
        key(&mut s, KeyCode::Enter);
        reply(&mut s, path_reply());
        key(&mut s, KeyCode::Down);
        key(&mut s, KeyCode::Down);
        insta::assert_snapshot!(format!("knowledge_path_{w}"), draw(&mut s, w, h));
    }
}

/// The TD4/TD5 join: with the map open, `?` is the map's own keys page (TD5 note 8) and `/` its
/// find (TD5 §1), never TD4's keys place or the palette; each frame is one place with one lit
/// cell. Once the map is closed, `?` on an empty message is TD4's keys place again.
#[test]
fn the_map_and_the_places_never_draw_over_each_other() {
    let (mut s, _) = opened();
    key(&mut s, KeyCode::Char('?'));
    assert!(s.help.is_none() && s.map.is_some());
    let frame = draw(&mut s, 80, 24);
    assert!(
        !frame.contains("type to find a key or a command"),
        "{frame}"
    );
    assert_eq!(frame.matches('▌').count(), 1, "{frame}");
    key(&mut s, KeyCode::Esc);
    key(&mut s, KeyCode::Char('/'));
    let frame = draw(&mut s, 80, 24);
    assert!(s.map.is_some() && !s.slash_drawn, "{frame}");
    assert!(!frame.contains("tab completes"), "{frame}");
    assert!(frame.contains("find"), "{frame}");
    assert_eq!(frame.matches('▌').count(), 1, "{frame}");
    // leave the map: the chat, then TD4's keys place from `?`
    for _ in 0..4 {
        if s.map.is_none() {
            break;
        }
        key(&mut s, KeyCode::Esc);
    }
    assert!(s.map.is_none());
    s.input = Default::default();
    key(&mut s, KeyCode::Char('?'));
    assert!(s.help.is_some());
    let frame = draw(&mut s, 80, 24);
    assert!(frame.contains("type to find a key or a command"), "{frame}");
    // a map reply while the keys place is open: the map takes the frame alone
    reply(&mut s, overview());
    let frame = draw(&mut s, 80, 24);
    assert!(
        !frame.contains("type to find a key or a command"),
        "{frame}"
    );
    assert_eq!(frame.matches('▌').count(), 1, "{frame}");
}

fn plain(s: &mut AppState, w: u16, h: u16) -> String {
    theme::with_look(theme::PLAIN, || {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| s.render(f)).unwrap();
        theme::assert_plain(t.backend().buffer())
    })
}

/// TD7 (§5): the map at 60 columns in ASCII, no colour, reduced motion: the first page, a thing,
/// the path.
#[test]
fn td7_the_map_reads_in_plain_ascii_at_60_columns() {
    let (mut s, _) = opened();
    insta::assert_snapshot!("td7_knowledge_map_60", plain(&mut s, 60, 24));
    let (mut s, _) = on_retry();
    insta::assert_snapshot!("td7_knowledge_node_60", plain(&mut s, 60, 24));
    key(&mut s, KeyCode::Char('p'));
    typed(&mut s, "session 38");
    key(&mut s, KeyCode::Enter);
    reply(&mut s, path_reply());
    insta::assert_snapshot!("td7_knowledge_path_60", plain(&mut s, 60, 24));
}

/// TD7 join: Enter on a person or a card in `/team` opens the map, then the map goes to it, and
/// ← comes back to the project's first page.
#[test]
fn the_team_opens_the_map_at_its_node() {
    let (mut s, _) = state();
    s.map_then = Some(format!("file:{RETRY}"));
    reply(&mut s, overview());
    assert!(s.map.is_some(), "the bare reply opened the map");
    assert_eq!(args(s.due_op()), format!("open file:{RETRY}"));
    reply(&mut s, retry_page());
    let out = draw(&mut s, 80, 24);
    assert!(out.contains("Retry::next_delay"), "on the node: {out}");
    assert_eq!(s.map_then, None);
    key(&mut s, KeyCode::Left);
    let out = draw(&mut s, 80, 24);
    assert!(out.contains("9,412 things"), "back on the project: {out}");
    // no store: the reply is an error, the notice stays and nothing is left to open later
    let (mut t, _) = state();
    t.map_then = Some("card:1".into());
    t.apply(&AgentEvent::CommandReply {
        name: "knowledge".into(),
        format: Default::default(),
        text: "no knowledge store yet".into(),
        is_error: true,
        data: json!({}),
    });
    assert!(t.map.is_none() && t.map_then.is_none());
}

/// TD7: a permission ask that arrives while the map is open is drawn and answered first (the
/// chat, the ask, one lit cell); the map is back after, where it was.
#[test]
fn an_ask_goes_before_the_map() {
    let (mut s, _) = on_retry();
    s.apply(&AgentEvent::PermissionRequested {
        request: hae_protocol::PermissionRequest {
            id: "p1".into(),
            session_id: "s".into(),
            permission: "bash".into(),
            patterns: vec!["ls".into()],
            metadata: json!({"command": "ls"}),
            always: vec![],
            tool_call_id: None,
            child: None,
        },
    });
    let out = draw(&mut s, 80, 24);
    assert!(
        out.contains("? run") && out.contains("waits for you"),
        "{out}"
    );
    assert!(!out.contains("Retry::next_delay"), "{out}");
    assert!(!s.map_shown() && s.map.is_some());
    // the map's keys do not act under the ask: ↓ does not move its selection
    assert_eq!(key(&mut s, KeyCode::Down), None);
    assert_eq!(s.map.as_ref().unwrap().stack.last().unwrap().sel, 1);
    s.apply(&AgentEvent::PermissionResolved {
        request_id: "p1".into(),
        reply: hae_protocol::PermissionReply::Reject { feedback: None },
    });
    s.pending.clear();
    let out = draw(&mut s, 80, 24);
    assert!(out.contains("Retry::next_delay"), "the map is back: {out}");
}

/// TD7: the store changed while the map is open: the page on screen is read again once nothing
/// is in flight, and keeps its selection; a build still running asks for nothing.
#[test]
fn the_open_map_reads_its_page_again_when_the_store_changes() {
    let updated = |building| AgentEvent::KnowledgeUpdated {
        nodes: 1,
        edges: 1,
        model_nodes: 0,
        building,
        rejected_items: 0,
        added: None,
        capped: false,
    };
    let (mut s, _) = on_retry();
    s.apply(&updated(true));
    assert_eq!(s.due_op(), None, "a build still running");
    s.apply(&updated(false));
    assert_eq!(args(s.due_op()), format!("open file:{RETRY}"));
    assert_eq!(s.due_op(), None, "once");
    let mut page = retry_page();
    page["page"]["groups"][0]["members"][1]["label"] = json!("Retry::next_wait");
    reply(&mut s, page);
    let out = draw(&mut s, 80, 24);
    assert!(out.contains("Retry::next_wait"), "{out}");
    assert_eq!(s.map.as_ref().unwrap().stack.last().unwrap().sel, 1);
    // on the first page, the bare reply is asked again
    let (mut s, _) = opened();
    s.apply(&updated(false));
    assert_eq!(args(s.due_op()), "");
    let mut o = overview();
    o["map"]["nodes"] = json!(9_999);
    reply(&mut s, o);
    assert!(draw(&mut s, 80, 24).contains("9,999 things"));
}

/// T51 (max_nodes): the terminal UI says once that `knowledge.max_nodes` cut a build.
#[test]
fn a_capped_knowledge_build_is_said_once() {
    let updated = |capped| AgentEvent::KnowledgeUpdated {
        nodes: 5,
        edges: 0,
        model_nodes: 0,
        building: false,
        rejected_items: 0,
        added: None,
        capped,
    };
    let (mut s, _) = on_retry();
    let said = |s: &AppState| {
        (s.entries.iter())
            .filter(|e| matches!(&e.block, crate::app::Block::Notice { text, .. } if text.contains("the map is full")))
            .count()
    };
    s.apply(&updated(false));
    assert_eq!(said(&s), 0);
    s.apply(&updated(true));
    s.apply(&updated(true));
    assert_eq!(said(&s), 1);
}
