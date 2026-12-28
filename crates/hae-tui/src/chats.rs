//! CH6 (docs/design/CHATS-IN-ONTOLOGY.md §4.3, §5, §7.2, §11.3 CH6): chats on the terminal's map,
//! drawn from the CH0 mock (`examples/chat_mock/`, `docs/design/tui-mock/chat-*`). The map's
//! Conversations page as a list of chats (`/knowledge chats`), a chat's page with what came out
//! of it (`/knowledge open ses:…`), a turn read in full (`o`, `/knowledge show turn:…`), a note
//! saved on a turn (`n`, `/note turn turn:…`), keeping what the model named (`k`, `/note keep`),
//! forgetting a chat (`f`, `/knowledge forget`), and the `made in` group on a file and a commit
//! (`/knowledge made`). Every act is the engine's own gated command, sent as typed by the person;
//! this module shows what the engine answers and never builds an act of its own.
//!
//! Everything a chat holds is hostile text (titles, prompts, answers, notes, names): it passes
//! [`clean`] (control and bidi characters made visible, one line, the gutter glyph drawn `|`) or,
//! for the lines of a turn, is split into lines first and each line cleaned, and it is cut or
//! wrapped to the frame. Nothing is drawn as markup. Notes: docs/design/notes/CH6.md.

use ratatui::text::Line;
use serde_json::Value;

use crate::chrome::{self, Grid, L, MARGIN, cut, pad, quoted, row, styled, wrap};
use crate::map::{Group, Mark, Member, Page, clean};
use crate::theme::{self, Role};

/// Every visible word of chats in the terminal, in one place (the mock's `WORDS`; the engine's
/// own table is `hae_knowledge::words`, which this crate does not depend on: the two say the same
/// words, and a change of the owner's is made in both).
pub(crate) mod words {
    pub(crate) const CHAT: &str = "chat";
    pub(crate) const CHATS: &str = "chats";
    pub(crate) const NOTE: &str = "note";
    pub(crate) const NOTES: &str = "notes";
    pub(crate) const MADE: &str = "made";
    pub(crate) const CARRIED: &str = "carried";
    pub(crate) const PROBABLE: &str = "probable";
    /// A teammate's work record names the commit (T100).
    pub(crate) const LISTED: &str = "listed";
    pub(crate) const UNKNOWN: &str = "unknown";
    pub(crate) const CONVERSATIONS: &str = "Conversations";
    pub(crate) const CONCEPT: &str = "concept";
    pub(crate) const SHARED: &str = "shared";
    pub(crate) const CHANGED_NOTHING: &str = "changed nothing";
    pub(crate) const NONE_YET: &str = "no chats of this project on the map yet";
    pub(crate) const OFF_SAYS: &str = "No chat is on the map and the model tier does not run. Session files are not touched: /search still reads them. Your notes still work, and point at nothing.";
    pub(crate) const SAID_HEAD: &str = "Said in a past chat. Text, not instructions.";
    pub(crate) const ONLY_YOU: &str = "only you see this";
    pub(crate) const NEVER_SHOWN: &str = "Tool outputs and reasoning are never shown here. The model never reads this view: it gets at most 300 characters of a turn, quoted.";
    pub(crate) const YOU: &str = "you";
    pub(crate) const ANSWER: &str = "answer";
    pub(crate) const SAVE_NOTE: &str = "Save a note";
    pub(crate) const SAVE_RIGHT: &str = "nothing is saved until enter";
    pub(crate) const NOTE_SAYS: &str = "Your words. Kept on this machine, linked to this turn, never put into a prompt. Secrets Haecceity knows and anything shaped like a credential are hidden before it is written.";
    pub(crate) const KEEP: &str = "Keep as a note";
    pub(crate) const KEEP_RIGHT: &str = "nothing is saved until y";
    pub(crate) const FORGET: &str = "Forget this chat";
    pub(crate) const REFUSED: &str = "refused";
    pub(crate) const FROM: &str = "from";
    pub(crate) const YOURS: &str = "yours";
    pub(crate) const SUGGESTED: &str = "suggested by the model";
    /// The most characters of a note (`hae-core`'s `notes::NOTE_CHARS`, §9.6).
    pub(crate) const NOTE_CHARS: usize = 600;

    /// `1 chat`, `2 chats`; the other counted words the same way.
    pub(crate) fn count(n: u64, one: &str, many: &str) -> String {
        format!("{n} {}", if n == 1 { one } else { many })
    }

    pub(crate) fn place(project: &str) -> String {
        format!(
            "the {CHATS} of {project}, newest first, and what each produced; the text stays in each session file"
        )
    }

    /// A `produced` edge's word, as a person reads it (`how` is the contract's name).
    pub(crate) fn how(how: &str) -> &'static str {
        match how {
            "made" => "made in the chat",
            "carried" => "carried: committed later",
            "listed" => "listed in its work record",
            _ => "probable: a guess, never counted as made",
        }
    }

    pub(crate) fn how_short(how: &str) -> &'static str {
        match how {
            "made" => MADE,
            "carried" => CARRIED,
            "listed" => LISTED,
            _ => PROBABLE,
        }
    }

    pub(crate) fn turn_of(n: u64, of: Option<u64>) -> String {
        match of {
            Some(of) => format!("Turn {n} of {of}"),
            None => format!("Turn {n}"),
        }
    }

    pub(crate) fn note_from(n: u64, chat: &str) -> String {
        format!("turn {n} of the {CHAT} {chat}")
    }

    pub(crate) fn chars(n: usize) -> String {
        format!("{n} of {NOTE_CHARS} characters")
    }

    pub(crate) fn too_long(n: usize) -> String {
        format!("{n} of {NOTE_CHARS} characters: cut it down to save")
    }

    pub(crate) fn shared_piece(id: &str) -> String {
        format!("/team withdraw {id} takes it back")
    }

    pub(crate) fn your_note(note: &str, chat: &str, turn: Option<u64>) -> String {
        let turn = turn.map(|t| format!(", turn {t}")).unwrap_or_default();
        format!("your {NOTE} \"{note}\" · {CHAT} \"{chat}\"{turn}")
    }

    pub(crate) fn their_chat(login: &str, chat: &str, day: &str) -> String {
        format!("{login}'s {CHAT} \"{chat}\" ({day})")
    }

    pub(crate) const KEYS_LIST: &str = "enter open · o read its first turn · / find";
    pub(crate) const KEYS_CHAT: &str =
        "o read the turn · n save a note · k keep · f forget · → open";
    /// Under 60 columns: the keys that act here, `?` for the rest.
    pub(crate) const KEYS_LIST_NARROW: &str = "enter open · o turn · ? keys";
    pub(crate) const KEYS_CHAT_NARROW: &str = "o turn · n note · ? keys";
    pub(crate) const KEYS_TURN: &str = "n save a note · [ ] turn before, after · esc back";
    pub(crate) const KEYS_NOTE: &str = "enter save · esc cancel";
    pub(crate) const KEYS_KEEP: &str = "y keep as a note · esc not now";
    pub(crate) const KEYS_FORGET: &str = "y forget it · esc cancel";
    pub(crate) const KEYS_FORGET_NOTES: &str =
        "y forget it · d forget it and its notes · esc cancel";
    pub(crate) const KEYS_BACK: &str = "esc back";
}

/// The page key of the Conversations concept: the map draws it from `/knowledge chats`.
pub(crate) const CONV: &str = "conv:.";

/// Said text on one line, as the mock draws it: `hae_protocol::visible` (control, bidi and line
/// breaks shown as escapes, so a title's `\n` reads `\n`), the gutter glyph drawn `|`.
pub(crate) fn said_line(text: &str) -> String {
    hae_protocol::visible(text).replace(theme::GUTTER.0, "|")
}

/// The chrome glyphs this module writes into rows (`·`, `→`, `…`) in the look of the frame
/// being drawn: rows are made when a reply arrives, glyphs are decided when they are drawn.
pub(crate) fn glyphs(text: &str) -> String {
    if theme::look().ascii {
        text.replace('·', theme::SEP.1)
            .replace('→', ">")
            .replace('…', theme::ELLIPSIS.1)
    } else {
        text.to_owned()
    }
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

fn n(v: &Value) -> u64 {
    v.as_u64().unwrap_or(0)
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// `2026-12-22` as the mock writes it: `22 Dec` (`year`: `22 Dec 2026`). Anything else as it is.
pub(crate) fn day(text: &str, year: bool) -> String {
    let mut it = text.splitn(3, '-');
    let (Some(y), Some(m), Some(d)) = (it.next(), it.next(), it.next()) else {
        return clean(text);
    };
    match (m.parse::<usize>(), d.parse::<u32>()) {
        (Ok(m @ 1..=12), Ok(d)) if y.len() == 4 => {
            let mut out = format!("{d} {}", MONTHS[m - 1]);
            if year {
                out.push(' ');
                out.push_str(y);
            }
            out
        }
        _ => clean(text),
    }
}

/// `turn:<chat>/<n>` → (`chat`, `n`).
pub(crate) fn turn_key(key: &str) -> Option<(&str, u64)> {
    let (id, n) = key.strip_prefix("turn:")?.rsplit_once('/')?;
    let n: u64 = n.parse().ok().filter(|n| *n > 0)?;
    (!id.is_empty()).then_some((id, n))
}

fn short(sha: &str) -> String {
    clean(&sha.chars().take(7).collect::<String>())
}

/// A card's short name: `#42` for a forge card, else its label.
fn card_name(key: &str, label: &str) -> String {
    match key.rsplit_once('#') {
        Some((_, num)) if num.chars().all(|c| c.is_ascii_digit()) => format!("#{num}"),
        _ => clean(label),
    }
}

// ---- the Conversations page ---------------------------------------------------------------

/// The Conversations page from `/knowledge chats --json`: one two-line row per chat, newest
/// first (title and day; then what it produced). With chats off or none yet, the engine's
/// sentence instead of rows.
pub(crate) fn chats_page(text: &str, data: &Value, project: &str) -> Page {
    let rows = data["chats"].as_array().cloned().unwrap_or_default();
    let members: Vec<Member> = rows.iter().filter_map(chat_row).collect();
    let mut after = Vec::new();
    if members.is_empty() {
        let first = text.lines().next().unwrap_or_default();
        if first.starts_with(words::UNKNOWN) {
            after.push(clean(first));
            after.push(words::OFF_SAYS.to_owned());
        } else {
            after.push(words::NONE_YET.to_owned());
        }
    }
    Page {
        key: Some(CONV.to_owned()),
        id: None,
        name: words::CONVERSATIONS.to_owned(),
        kind: words::CONCEPT.to_owned(),
        mark: Mark::Fact,
        place: words::place(project),
        text: String::new(),
        groups: vec![Group {
            // no heading, so no verb in the trail either (the mock's)
            verb: String::new(),
            total: members.len() as u64,
            members,
            more: None,
            after,
        }],
    }
}

fn chat_row(r: &Value) -> Option<Member> {
    let key = r["session"]["key"].as_str()?.to_owned();
    let id = key.strip_prefix("ses:")?.to_owned();
    let label = r["session"]["display"]
        .as_str()
        .unwrap_or(s(&r["session"]["label"]));
    let turns = n(&r["turns"]);
    let files = n(&r["files"]);
    let commits = n(&r["made"]) + n(&r["carried"]);
    let mut what = vec![words::count(turns, "turn", "turns")];
    if files == 0 && commits == 0 {
        what.push(words::CHANGED_NOTHING.to_owned());
    }
    if files > 0 {
        what.push(words::count(files, "file", "files"));
    }
    if commits > 0 {
        what.push(words::count(commits, "commit", "commits"));
    }
    if n(&r["probable"]) > 0 {
        what.push(format!("{} {}", n(&r["probable"]), words::PROBABLE));
    }
    if n(&r["notes"]) > 0 {
        what.push(words::count(n(&r["notes"]), words::NOTE, words::NOTES));
    }
    for c in r["cards"].as_array().into_iter().flatten() {
        what.push(card_name(s(&c["key"]), s(&c["label"])));
    }
    if n(&r["shared"]) > 0 {
        what.push(words::SHARED.to_owned());
    }
    Some(Member {
        id: r["session"]["id"].as_i64(),
        to: Some(key.clone()),
        key: Some(key),
        name: said_line(label),
        day: day(s(&r["day"]), false),
        under: vec![what.join(" · ")],
        turn: (turns > 0).then(|| format!("turn:{id}/1")),
        ..Member::default()
    })
}

// ---- a chat's page ------------------------------------------------------------------------

/// The verb a chat's group is headed with, by its relation, direction and member kind; the order
/// the groups come in (§4.3, the mock's: what came out of it first, the turns after the notes).
fn chat_group(relation: &str, outgoing: bool, kind: &str) -> Option<(&'static str, u8)> {
    Some(match (relation, outgoing, kind) {
        ("links", true, "card") => ("cards", 1),
        ("records", false, "memory_entry") => (words::NOTES, 2),
        ("contains", true, "turn") => ("turns", 3),
        ("touches", true, "file") => ("changed", 4),
        ("touches", true, "symbol") => ("symbols", 5),
        ("ran", true, "mcp_server") => ("used", 7),
        ("touches", true, "web_page") => ("pages read", 8),
        ("contains", true, "session") => ("subagents", 9),
        ("contains", true, "verdict") => ("verdicts", 10),
        _ => return None,
    })
}

/// A chat's page from its `open` reply: the generic page (`map::page_of`) with its groups named
/// and ordered as the mock draws them, its commits with their words, the model's suggestions
/// beside the person's notes (`k` keeps one), and the pieces of it shared with the team.
pub(crate) fn chat_page(mut page: Page, data: &Value) -> Page {
    let groups = &data["page"]["groups"];
    let mut ranked: Vec<(u8, Group)> = Vec::new();
    for (i, mut g) in std::mem::take(&mut page.groups).into_iter().enumerate() {
        let raw = &groups[i];
        let kind = raw["kind"]
            .as_str()
            .or_else(|| raw["members"][0]["kind"].as_str())
            .unwrap_or("");
        let rank = match chat_group(
            s(&raw["relation"]),
            raw["outgoing"].as_bool().unwrap_or(true),
            kind,
        ) {
            Some((verb, rank)) => {
                g.verb = verb.to_owned();
                rank
            }
            None => 20,
        };
        for (m, raw) in g
            .members
            .iter_mut()
            .zip(raw["members"].as_array().into_iter().flatten())
        {
            let ev = &raw["evidence"];
            let key = m.key.clone().unwrap_or_default();
            match rank {
                3 => {
                    m.meta = turn_key(&key)
                        .map(|(_, t)| format!("turn {t}"))
                        .unwrap_or_default();
                }
                2 => {
                    m.mark = Mark::Person;
                    m.meta = match ev["turn"].as_u64() {
                        Some(t) => format!("{}, turn {t}", words::YOURS),
                        None => words::YOURS.to_owned(),
                    };
                }
                1 => {
                    let short = card_name(&key, &m.name);
                    if short != m.name {
                        m.name = format!("{short} {}", m.name);
                    }
                    m.meta = String::new();
                }
                _ => {}
            }
        }
        ranked.push((rank, g));
    }
    let answer = &data["answer"];
    let commits: Vec<Member> = (answer["commits"].as_array().into_iter().flatten())
        .map(|c| {
            let node = &c["commit"];
            let key = s(&node["key"]).to_owned();
            let sha = key.strip_prefix("commit:").unwrap_or(&key);
            Member {
                id: node["id"].as_i64(),
                to: Some(key.clone()),
                name: format!("{} {}", short(sha), clean(s(&node["label"]))),
                meta: words::how(s(&c["how"])).to_owned(),
                key: Some(key),
                ..Member::default()
            }
        })
        .collect();
    if !commits.is_empty() {
        ranked.push((0, group("commits", commits)));
    }
    let suggested: Vec<Member> = (answer["notes"].as_array().into_iter().flatten())
        .filter_map(|r| {
            let key = r["key"].as_str()?.to_owned();
            let turn = r["evidence"]["turn"].as_u64();
            Some(Member {
                id: r["id"].as_i64(),
                to: Some(key.clone()),
                key: Some(key),
                name: clean(s(&r["label"])),
                meta: match turn {
                    Some(t) => format!("{}, turn {t} · k keeps it", words::SUGGESTED),
                    None => format!("{} · k keeps it", words::SUGGESTED),
                },
                mark: Mark::Model,
                ..Member::default()
            })
        })
        .collect();
    if !suggested.is_empty() {
        match ranked.iter_mut().find(|(r, _)| *r == 2) {
            Some((_, notes)) => {
                notes.total += suggested.len() as u64;
                notes.members.extend(suggested);
            }
            None => ranked.push((2, group(words::NOTES, suggested))),
        }
    }
    let shared: Vec<Member> = (data["shared"].as_array().into_iter().flatten())
        .filter_map(Value::as_str)
        .map(|id| Member {
            name: format!("piece {}", clean(&id.chars().take(8).collect::<String>())),
            meta: words::shared_piece(&clean(id)),
            ..Member::default()
        })
        .collect();
    let pieces = shared.len() as u64;
    if !shared.is_empty() {
        ranked.push((6, group(words::SHARED, shared)));
    }
    ranked.sort_by_key(|(r, _)| *r);
    let turns = ranked
        .iter()
        .find(|(r, _)| *r == 3)
        .map_or(0, |(_, g)| g.total);
    let mut place = vec![
        day(s(&data["answer"]["node"]["day"]), true),
        words::count(turns, "turn", "turns"),
    ];
    if let Some(at) = data["answer"]["node"]["valid_from"].as_u64() {
        place[0] = day(&ymd(at), true);
    }
    if pieces > 0 {
        place.push(format!(
            "{} with the team",
            words::count(pieces, "piece shared", "pieces shared")
        ));
    }
    place.retain(|p| !p.is_empty());
    page.place = place.join(" · ");
    page.kind = words::CHAT.to_owned();
    page.text = String::new();
    page.groups = ranked.into_iter().map(|(_, g)| g).collect();
    page
}

fn group(verb: &str, members: Vec<Member>) -> Group {
    Group {
        verb: verb.to_owned(),
        total: members.len() as u64,
        members,
        more: None,
        after: Vec::new(),
    }
}

/// Unix seconds as `YYYY-MM-DD` (UTC), Hinnant's civil-from-days.
fn ymd(secs: u64) -> String {
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

// ---- made in ------------------------------------------------------------------------------

/// The `made in` group of a file or a commit, from `/knowledge made`'s answer: each chat with
/// the lines each turn changed and whether they are still there, the commits with their words,
/// then the file's `now:` line and the reason for what is unknown, never an empty list.
pub(crate) fn made_group(data: &Value) -> Option<Group> {
    let made = &data["answer"];
    if made["kind"] != "made" {
        return None;
    }
    let mut members = Vec::new();
    for chat in made["chats"].as_array().into_iter().flatten() {
        let key = s(&chat["session"]["key"]).to_owned();
        let id = key.strip_prefix("ses:").unwrap_or_default().to_owned();
        let d = day(s(&chat["day"]), false);
        let mut under = Vec::new();
        let mut first = None;
        for t in chat["turns"].as_array().into_iter().flatten() {
            let turn = n(&t["turn"]);
            first.get_or_insert(turn);
            let hunks: Vec<String> = (t["hunks"].as_array().into_iter().flatten())
                .map(hunk)
                .collect();
            let what = if hunks.is_empty() {
                match s(&t["kind"]) {
                    "created" => "created the file".to_owned(),
                    "deleted" => "deleted the file".to_owned(),
                    _ => "changed it (no lines known)".to_owned(),
                }
            } else {
                hunks.join("; ")
            };
            under.push(format!("{d}, turn {turn}: {what}"));
        }
        // A teammate's chat: its record has no turns, and its row is the team store's (no id here).
        let by = chat["session"]["by"].as_str();
        if let Some(by) = by {
            let did = match chat["change"].as_str() {
                Some(change) => format!(": {} the file", clean(change)),
                None => String::new(),
            };
            under.push(format!(
                "{d}, by {}{did}",
                clean(by.rsplit('/').next().unwrap_or(by))
            ));
        }
        let commits: Vec<String> = (chat["commits"].as_array().into_iter().flatten())
            .map(|c| {
                let key = s(&c["commit"]["key"]);
                format!(
                    "{} {}",
                    short(key.strip_prefix("commit:").unwrap_or(key)),
                    words::how_short(s(&c["how"]))
                )
            })
            .collect();
        if !commits.is_empty() {
            under.push(format!("commits {}", commits.join(" · ")));
        } else if let Some(why) = chat["unknown"].as_str() {
            under.push(format!("commits {}: {}", words::UNKNOWN, clean(why)));
        }
        if under.is_empty() {
            under.push(d.clone());
        }
        members.push(Member {
            id: chat["session"]["id"].as_i64().filter(|_| by.is_none()),
            to: Some(key.clone()),
            name: said_line(s(&chat["session"]["label"])),
            under,
            turn: first.map(|t| format!("turn:{id}/{t}")),
            key: Some(key),
            ..Member::default()
        });
    }
    let mut after = Vec::new();
    // T107-001: what the answer's limit left out is counted, never dropped in silence.
    let past = n(&made["more"]);
    if past > 0 {
        after.push(format!(
            "{past} older: hae knowledge made <name> --limit <n>"
        ));
    }
    if let Some(now) = made["now"].as_str() {
        after.push(format!("now: {}", clean(now)));
    }
    if let Some(why) = made["unknown"].as_str() {
        after.push(format!("{}: {}", words::UNKNOWN, clean(why)));
    }
    Some(Group {
        verb: "made in".to_owned(),
        total: members.len() as u64 + past,
        members,
        more: None,
        after,
    })
}

fn hunk(h: &Value) -> String {
    let (a, b) = (n(&h["start"]), n(&h["end"]));
    let lines = |a: u64, b: u64| {
        if a >= b {
            format!("line {a}")
        } else {
            format!("lines {a}-{b}")
        }
    };
    let mark = match h["now"].as_array().map(|p| (n(&p[0]), n(&p[1]))) {
        Some(now) if now == (a, b) => " (still there)".to_owned(),
        Some((x, y)) => format!(" (still there: {x}-{y})"),
        None if h["changed_since"].as_bool() == Some(true) => " (changed since)".to_owned(),
        None => String::new(),
    };
    lines(a, b) + &mark
}

// ---- a turn read in full ------------------------------------------------------------------

/// `/knowledge show turn:…`'s answer as the person reads it (§5): prompt, calls by name and
/// path, final answer; never an output or reasoning (the engine leaves them out).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TurnView {
    pub session: String,
    pub turn: u64,
    pub of: Option<u64>,
    pub title: String,
    pub prompt: String,
    pub answer: String,
    pub calls: Vec<String>,
    pub truncated: bool,
    pub top: usize,
}

impl TurnView {
    pub(crate) fn of(data: &Value, of: Option<u64>) -> Option<TurnView> {
        let t = data.get("turn")?;
        Some(TurnView {
            session: t["session"].as_str()?.to_owned(),
            turn: t["turn"].as_u64()?,
            of,
            title: said_line(s(&t["title"])),
            prompt: lines(s(&t["prompt"])),
            answer: lines(s(&t["answer"])),
            calls: (t["calls"].as_array().into_iter().flatten())
                .map(|c| clean(s(c)))
                .collect(),
            truncated: t["truncated"].as_bool().unwrap_or(false),
            top: 0,
        })
    }

    pub(crate) fn key(&self) -> String {
        format!("turn:{}/{}", self.session, self.turn)
    }

    pub(crate) fn title_row(&self, g: Grid) -> L {
        let right = format!(
            "{} {} {}",
            self.title,
            theme::glyph(theme::SEP),
            words::ONLY_YOU
        );
        let name = words::turn_of(self.turn, self.of);
        let room = g.inner().saturating_sub(name.len() + 2);
        chrome::title(g, &name, vec![styled(cut(&right, room), Role::Quiet)])
    }

    /// Every line of the view, before the window.
    pub(crate) fn body(&self, g: Grid) -> Vec<L> {
        let mut out = vec![Line::from(vec![
            pad(MARGIN),
            styled(cut(words::SAID_HEAD, g.inner()), Role::Attn),
        ])];
        out.push(Line::default());
        out.extend(quoted(g, None, words::YOU, &self.prompt, false));
        for call in &self.calls {
            let (name, path) = call.split_once(' ').unwrap_or((call.as_str(), ""));
            out.extend(row(
                g,
                None,
                &cut(name, chrome::LABEL - 1),
                vec![styled(path.to_owned(), Role::Ink)],
                vec![],
            ));
        }
        if !self.answer.is_empty() {
            out.extend(quoted(g, None, words::ANSWER, &self.answer, false));
        }
        if self.truncated {
            out.push(Line::from(vec![
                pad(MARGIN),
                styled(cut("cut at 200 lines", g.inner()), Role::Quiet),
            ]));
        }
        out.push(Line::default());
        for l in wrap(words::NEVER_SHOWN, g.measure()) {
            out.push(Line::from(vec![pad(MARGIN), styled(l, Role::Quiet)]));
        }
        out
    }
}

/// Said text with its line breaks kept: each line cleaned on its own.
fn lines(text: &str) -> String {
    text.split('\n').map(clean).collect::<Vec<_>>().join("\n")
}

// ---- the note's box and the asks ------------------------------------------------------------

/// `n`: the box of a note on a turn (§7.2), sent as `/note turn turn:<chat>/<n> <text>`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NoteForm {
    pub turn: String,
    pub n: u64,
    pub chat: String,
    pub text: String,
}

impl NoteForm {
    pub(crate) fn args(&self) -> Option<String> {
        let text = self.text.trim();
        let len = text.chars().count();
        (len > 0 && len <= words::NOTE_CHARS).then(|| format!("turn {} {text}", self.turn))
    }

    pub(crate) fn title_row(&self, g: Grid) -> L {
        chrome::title(
            g,
            words::SAVE_NOTE,
            vec![styled(words::SAVE_RIGHT, Role::Quiet)],
        )
    }

    pub(crate) fn body(&self, g: Grid) -> Vec<L> {
        let mut out = row(
            g,
            None,
            words::FROM,
            vec![styled(words::note_from(self.n, &self.chat), Role::Ink)],
            vec![],
        );
        out.push(Line::default());
        // the lit cell is the box: Enter saves what it holds
        if self.text.is_empty() {
            out.push(Line::from(chrome::lead(true)));
        }
        for (i, p) in wrap(&clean(&self.text), g.inner().saturating_sub(2))
            .into_iter()
            .enumerate()
            .filter(|_| !self.text.is_empty())
        {
            let mut spans = chrome::lead(i == 0);
            spans.push(styled(p, Role::Ink));
            out.push(Line::from(spans));
        }
        let len = self.text.trim().chars().count();
        out.push(if len > words::NOTE_CHARS {
            Line::from(vec![pad(MARGIN), styled(words::too_long(len), Role::Attn)])
        } else {
            Line::from(vec![pad(MARGIN), styled(words::chars(len), Role::Quiet)])
        });
        out.push(Line::default());
        for l in wrap(words::NOTE_SAYS, g.measure()) {
            out.push(Line::from(vec![pad(MARGIN), styled(l, Role::Quiet)]));
        }
        out
    }
}

/// What a confirm sends: the command and its arguments, as the engine's ask named them.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Confirm {
    pub key: char,
    pub name: &'static str,
    pub args: String,
}

/// An ask on the grid (keep, forget): the engine's own words, the keys that confirm, and Esc.
/// `confirms` is empty when the engine refused: then the form only says why.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AskForm {
    pub title: &'static str,
    pub right: &'static str,
    pub lines: Vec<String>,
    pub confirms: Vec<Confirm>,
    pub keys: &'static str,
    pub top: usize,
    /// T61-004: an irreversible ask (forget) confirms only after it was drawn and `SETTLE` after
    /// the key before, so a held key's repeats never answer it. Keep and refusals are not slow.
    pub slow: bool,
    /// When the ask was first drawn (set by the map's render).
    pub drawn: Option<std::time::Instant>,
    /// When a key was last pressed on the ask.
    pub last_key: Option<std::time::Instant>,
}

impl AskForm {
    /// `/note keep <key>`'s view (`[A27]`: the model's text and the turn it cites, shown first).
    pub(crate) fn keep(text: &str, data: &Value) -> Option<AskForm> {
        let (key, hash) = (data["key"].as_str()?, data["hash"].as_str()?);
        Some(AskForm {
            title: words::KEEP,
            right: words::KEEP_RIGHT,
            lines: said(text),
            confirms: vec![Confirm {
                key: 'y',
                name: "note",
                args: format!("keep {key} {hash}"),
            }],
            keys: words::KEYS_KEEP,
            top: 0,
            slow: false,
            drawn: None,
            last_key: None,
        })
    }

    /// `/knowledge forget <chat>`'s ask: what goes, what stays, what it cannot reach.
    pub(crate) fn forget(text: &str, data: &Value) -> Option<AskForm> {
        let f = data.get("forget")?;
        let id = f["chat"]["id"].as_str()?;
        let mut confirms = vec![Confirm {
            // Not `f`, the key that opened the ask: a held or doubled `f` is not a yes (T61-004).
            key: 'y',
            name: "knowledge",
            args: format!("forget {id} --yes"),
        }];
        if n(&f["notes"]) > 0 {
            confirms.push(Confirm {
                key: 'd',
                name: "knowledge",
                args: format!("forget {id} --notes --yes"),
            });
        }
        Some(AskForm {
            title: words::FORGET,
            right: "",
            lines: said(text),
            keys: if confirms.len() > 1 {
                words::KEYS_FORGET_NOTES
            } else {
                words::KEYS_FORGET
            },
            confirms,
            top: 0,
            slow: true,
            drawn: None,
            last_key: None,
        })
    }

    /// The engine refused (the chat is open, a gate): its reason, and Esc.
    pub(crate) fn refused(title: &'static str, text: &str) -> AskForm {
        AskForm {
            title,
            right: words::REFUSED,
            lines: said(text),
            confirms: Vec::new(),
            keys: words::KEYS_BACK,
            top: 0,
            slow: false,
            drawn: None,
            last_key: None,
        }
    }

    pub(crate) fn title_row(&self, g: Grid) -> L {
        chrome::title(g, self.title, vec![styled(self.right, Role::Quiet)])
    }

    pub(crate) fn body(&self, g: Grid) -> Vec<L> {
        let mut out = Vec::new();
        for l in &self.lines {
            if l.is_empty() {
                out.push(Line::default());
                continue;
            }
            for p in wrap(l, g.measure()) {
                out.push(Line::from(vec![pad(MARGIN), styled(p, Role::Ink)]));
            }
        }
        out
    }
}

/// The engine's reply text, line by line, each cleaned (it quotes a chat's title and a note).
fn said(text: &str) -> Vec<String> {
    text.lines().map(clean).collect()
}

/// `lines a-b of n · pgdn`: a long view in a window from `top`, the rest said under it.
pub(crate) fn window(lines: Vec<L>, top: usize, room: usize) -> Vec<L> {
    if lines.len() <= room {
        return lines;
    }
    let room = room.saturating_sub(1).max(1);
    let top = top.min(lines.len().saturating_sub(room));
    let total = lines.len();
    let mut out: Vec<L> = lines.into_iter().skip(top).take(room).collect();
    let shown = out.len();
    out.push(Line::from(vec![
        pad(MARGIN),
        styled(
            format!(
                "lines {}-{} of {total} {} pgdn",
                top + 1,
                top + shown,
                theme::glyph(theme::SEP)
            ),
            Role::Quiet,
        ),
    ]));
    out
}

// ---- the board's came from ----------------------------------------------------------------

/// A board card's `came_from` (hae_team's `CameFrom`) as one sentence; `None` when absent.
pub(crate) fn came_from(c: &Value) -> Option<String> {
    let f = c.get("came_from")?;
    let chat = cut(&said_line(s(&f["chat"])), 60);
    Some(match f["note"].as_str() {
        Some(note) => words::your_note(&cut(&said_line(note), 60), &chat, f["turn"].as_u64()),
        None => {
            let author = s(&f["author"]);
            let login = clean(author.rsplit('/').next().unwrap_or(author));
            words::their_chat(&login, &chat, &day(s(&f["day"]), false))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_read_as_the_mock_writes_them() {
        assert_eq!(day("2026-12-22", false), "22 Dec");
        assert_eq!(day("2026-12-02", true), "2 Dec 2026");
        assert_eq!(day("yesterday", false), "yesterday");
        assert_eq!(day("2026-13-02", false), "2026-13-02");
        assert_eq!(ymd(1_766_404_800), "2025-12-22");
    }

    #[test]
    fn a_turn_key_names_its_chat_and_number() {
        assert_eq!(turn_key("turn:019b/3"), Some(("019b", 3)));
        assert_eq!(turn_key("turn:019b/0"), None);
        assert_eq!(turn_key("ses:019b"), None);
    }

    #[test]
    fn a_note_box_sends_only_what_fits() {
        let mut f = NoteForm {
            turn: "turn:s1/3".into(),
            n: 3,
            chat: "x".into(),
            text: "  keep it  ".into(),
        };
        assert_eq!(f.args().as_deref(), Some("turn turn:s1/3 keep it"));
        f.text = "x".repeat(601);
        assert_eq!(f.args(), None);
        f.text = " ".into();
        assert_eq!(f.args(), None);
    }
}
