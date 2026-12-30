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
//! wrapped to the frame. Nothing is drawn as markup. Notes: docs/design/notes/CH6.md; the lines
//! chosen in a turn, the pieces and records sent to the team: docs/design/notes/TT1.md.

use std::ops::Range;

use ratatui::text::Line;
use serde_json::Value;

use crate::chrome::{self, Grid, L, MARGIN, cut, pad, quoted, row, styled, wrap};
use crate::map::{Group, Mark, Member, Page, clean};
use crate::theme::{self, Glyph, Role};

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
    /// A part of the chat is proven in the commit (AR1).
    pub(crate) const PARTLY: &str = "partly";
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

    /// `hae_knowledge::words::runs`'s words.
    pub(crate) fn partly(runs: u64, of: u64, lines: u64) -> String {
        let word = if of == 1 { "run" } else { "runs" };
        format!(
            "{PARTLY} from this {CHAT}: {runs} of {of} {word} of its lines ({lines} lines) are in this commit"
        )
    }

    /// The work record of a chat (PG3's `record`), after the label `record`.
    pub(crate) fn record(state: &str, day: Option<&str>) -> Option<String> {
        Some(match (state, day) {
            ("published", Some(day)) => format!("published to the team on {day}"),
            ("published", None) => "published to the team".to_owned(),
            ("waiting", _) => "waiting to be sent to the team".to_owned(),
            ("none", _) => "not published".to_owned(),
            _ => return None,
        })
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

    pub(crate) fn lines_from(lines: usize, n: u64, chat: &str) -> String {
        format!(
            "{} of {}",
            count(lines as u64, "line", "lines"),
            note_from(n, chat)
        )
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
    pub(crate) const KEYS_TURN: &str =
        "n save a note · v select lines · [ ] turn before, after · esc back";
    pub(crate) const KEYS_NOTE: &str = "enter save · esc cancel";
    pub(crate) const KEYS_KEEP: &str = "y keep as a note · esc not now";
    pub(crate) const KEYS_FORGET: &str = "y forget it · esc cancel";
    pub(crate) const KEYS_FORGET_NOTES: &str =
        "y forget it · d forget it and its notes · esc cancel";
    pub(crate) const KEYS_BACK: &str = "esc back";
    pub(crate) const ISSUE: &str = "Open an issue";
    pub(crate) const ISSUE_RIGHT: &str = "nothing is sent until enter";
    pub(crate) const ISSUE_ASKS: &str = "reading what would be posted…";
    pub(crate) const ISSUE_WAITS: &str = "an issue is on its way: wait for its answer";
    pub(crate) const OPENED: &str = "opened";
    pub(crate) const KEYS_ISSUE: &str = "enter open the issue · esc cancel";
    /// Its last line was not on screen yet: Enter does nothing.
    pub(crate) const KEYS_READ_ON: &str = "pgdn reads on · esc cancel";
    pub(crate) const KEYS_OPENING: &str = "opening the issue…";
    /// With a note selected, or on its page.
    pub(crate) const KEYS_OF_NOTE: &str = "enter open · i open an issue · ? keys";
    pub(crate) const KEYS_OF_NOTE_NARROW: &str = "i open an issue · ? keys";
    /// The same with sharing on.
    pub(crate) const KEYS_OF_NOTE_SHARE: &str = "enter open · i open an issue · s share · ? keys";
    pub(crate) const KEYS_OF_NOTE_SHARE_NARROW: &str = "i issue · s share · ? keys";
    pub(crate) const SHARE: &str = "Share with the team";
    pub(crate) const KEYS_SHARE: &str = "enter sign and share · esc cancel";
    pub(crate) const SHARE_ASKS: &str = "reading what would leave…";
    pub(crate) const PUBLISH: &str = "Publish the work record";
    pub(crate) const KEYS_PUBLISH: &str = "enter sign and publish · esc cancel";
    pub(crate) const P_PUBLISH: &str = "p publish";
    pub(crate) const TEAM_WAITS: &str = "the team's last answer is on its way: wait for it";
    pub(crate) const CHOOSE_FIRST: &str = "v selects the lines to share first";
    pub(crate) const NOT_THIS_CHAT: &str = "only lines of the chat open in this window can be shared, and these are not in its turn. Save a note on them (n) and share the note.";

    /// A note that already is a card or an issue (`/note show`'s `card`).
    pub(crate) fn already(card: &str) -> String {
        match card.strip_prefix("card:").unwrap_or(card) {
            issue if issue.contains('#') => format!("this {NOTE} already is the issue {issue}"),
            _ => format!("this {NOTE} already is a card on the team board"),
        }
    }

    /// The key row while a confirm on Enter is on its way.
    pub(crate) fn sending(title: &str) -> &'static str {
        match title {
            SHARE => "sharing…",
            PUBLISH => "publishing…",
            _ => KEYS_OPENING,
        }
    }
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
        record: None,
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
                4 => {
                    let path = key.strip_prefix("file:");
                    let ranges = (data["answer"]["changed"].as_array().into_iter().flatten())
                        .find(|c| c["path"].as_str() == path)
                        .and_then(|c| ranges(&c["ranges"]));
                    if let Some(ranges) = ranges {
                        m.meta = ranges;
                    }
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
                // on a line of its own, whole at every width
                under: partly(c).into_iter().collect(),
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
    let record = &data["record"];
    let on = record["day"].as_str().map(|d| day(d, true));
    page.record = words::record(s(&record["state"]), on.as_deref()).map(|word| Record {
        word,
        publish: (page.key.as_deref())
            .and_then(|k| k.strip_prefix("ses:"))
            .filter(|_| record["publish"].as_bool() == Some(true))
            .map(str::to_owned),
    });
    page.kind = words::CHAT.to_owned();
    page.text = String::new();
    page.groups = ranked.into_iter().map(|(_, g)| g).collect();
    page
}

/// What the engine says of a chat's work record; `publish`: the chat, when it goes only if the
/// person publishes it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Record {
    pub word: String,
    pub publish: Option<String>,
}

/// A commit's `partly {runs, of, lines}` as the engine's sentence.
fn partly(commit: &Value) -> Option<String> {
    let p = &commit["partly"];
    let runs = p["runs"].as_u64().filter(|r| *r > 0)?;
    Some(words::partly(runs, n(&p["of"]), n(&p["lines"])))
}

/// `lines 40-61, 80`: every range, six at most, then how many more. `None` without any.
fn ranges(v: &Value) -> Option<String> {
    let all: Vec<(u64, u64)> = (v.as_array()?.iter())
        .map(|r| (n(&r[0]), n(&r[1])))
        .collect();
    let one = |(a, b): &(u64, u64)| match a == b {
        true => a.to_string(),
        false => format!("{a}-{b}"),
    };
    let shown: Vec<String> = all.iter().take(6).map(one).collect();
    let word = match all.as_slice() {
        [] => return None,
        [(a, b)] if a == b => "line",
        _ => "lines",
    };
    let more = match all.len() - shown.len() {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    Some(format!("{word} {}{more}", shown.join(", ")))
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
        let of_commit = made["subject"]["kind"] == "commit";
        let commits: Vec<String> = (chat["commits"].as_array().into_iter().flatten())
            .map(|c| {
                let key = s(&c["commit"]["key"]);
                format!(
                    "{} {}",
                    short(key.strip_prefix("commit:").unwrap_or(key)),
                    match partly(c) {
                        Some(_) => words::PARTLY,
                        None => words::how_short(s(&c["how"])),
                    }
                )
            })
            .collect();
        // On the commit's own page the row says how much of the chat is in it.
        let proven = (chat["commits"].as_array().into_iter().flatten())
            .find_map(partly)
            .filter(|_| of_commit);
        if let Some(proven) = proven {
            under.push(proven);
        } else if !commits.is_empty() {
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
///
/// TT1: only the lines of the prompt and of the answer can hold the focus or be selected
/// (`[A14]`), numbered from 0 as `/team share turn` numbers them from 1.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TurnView {
    pub session: String,
    pub turn: u64,
    pub of: Option<u64>,
    pub title: String,
    pub prompt: Vec<String>,
    pub answer: Vec<String>,
    pub calls: Vec<String>,
    pub truncated: bool,
    pub top: usize,
    /// The focused line, once ↑ or ↓ was pressed.
    pub at: Option<usize>,
    /// Where the selection started; it goes to `at`.
    pub from: Option<usize>,
    /// The last frame: the rows of each line, how many rows were shown, and of how many.
    drawn: (Vec<Range<usize>>, usize, usize),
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
            at: None,
            from: None,
            drawn: Default::default(),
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

    /// Every row of the view before the window, and the rows of each line of the prompt and the
    /// answer.
    fn rows(&self, g: Grid) -> (Vec<L>, Vec<Range<usize>>) {
        let mut out = vec![Line::from(vec![
            pad(MARGIN),
            styled(cut(words::SAID_HEAD, g.inner()), Role::Attn),
        ])];
        out.push(Line::default());
        let mut at = Vec::new();
        let mut said = |out: &mut Vec<L>, label: &str, text: &[String]| {
            for (i, l) in text.iter().enumerate() {
                let mut rows = quoted(g, None, if i == 0 { label } else { "" }, l, false);
                let head = usize::from(g.narrow);
                if i > 0 {
                    rows.drain(..head);
                }
                let start = out.len() + if i == 0 { head } else { 0 };
                out.extend(rows);
                at.push(start..out.len());
            }
        };
        said(&mut out, words::YOU, &self.prompt);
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
        said(&mut out, words::ANSWER, &self.answer);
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
        (out, at)
    }

    /// The view in `room` rows, and whether the lit cell is among them: every row of the
    /// selection, or the first row in sight of the focused line.
    pub(crate) fn body(&mut self, g: Grid, room: usize) -> (Vec<L>, bool) {
        let (mut rows, at) = self.rows(g);
        // `window` keeps a row for its own line when not all fit
        let shown = match rows.len() <= room {
            true => room,
            false => room.saturating_sub(1).max(1),
        };
        let resized = (self.drawn.1, self.drawn.2) != (shown, rows.len());
        self.drawn = (at, shown, rows.len());
        if let Some(i) = self.at.filter(|i| resized && !self.in_sight(*i)) {
            self.top = self.drawn.0[i].start;
        }
        self.clamp();
        let sight = self.top..self.top + shown;
        let mut lit = false;
        let chosen = self.chosen();
        for i in chosen
            .clone()
            .or(self.at.map(|i| i..i + 1))
            .into_iter()
            .flatten()
        {
            for r in self.drawn.0[i].clone().filter(|r| sight.contains(r)) {
                light(&mut rows[r]);
                lit = true;
                if chosen.is_none() {
                    break;
                }
            }
        }
        (window(rows, self.top, room), lit)
    }

    fn in_sight(&self, i: usize) -> bool {
        let (at, shown, _) = &self.drawn;
        (at.get(i)).is_some_and(|r| r.start < self.top + shown && r.end > self.top)
    }

    fn clamp(&mut self) {
        self.top = (self.top).min(self.drawn.2.saturating_sub(self.drawn.1));
    }

    /// ↑ and ↓: the focus goes to the next line; a line, or tool rows, longer than the window go
    /// by row by row, so that nothing is passed unseen.
    pub(crate) fn step(&mut self, down: bool) {
        let end = self.top + self.drawn.1;
        let line = |i: usize| self.drawn.0.get(i).cloned();
        match self.at {
            None => match (0..self.drawn.0.len()).find(|i| self.in_sight(*i)) {
                Some(i) => self.at = Some(i),
                None if down => self.top += 1,
                None => self.top = self.top.saturating_sub(1),
            },
            Some(i) if down => match (line(i), line(i + 1)) {
                (Some(here), Some(next)) if here.end <= end => {
                    self.top += usize::from(next.start >= end);
                    if next.start < self.top + self.drawn.1 {
                        self.at = Some(i + 1);
                    }
                }
                _ => self.top += 1,
            },
            Some(i) => match (line(i), i.checked_sub(1).and_then(line)) {
                (Some(here), Some(before)) if here.start >= self.top => {
                    self.top -= usize::from(before.end <= self.top);
                    if before.end > self.top {
                        self.at = Some(i - 1);
                    }
                }
                _ => self.top = self.top.saturating_sub(1),
            },
        }
        self.clamp();
    }

    /// Page up and down: ten rows, and the focus, once there is one, to a line in sight.
    pub(crate) fn page(&mut self, down: bool) {
        self.top = match down {
            true => self.top + 10,
            false => self.top.saturating_sub(10),
        };
        self.clamp();
        if self.at.is_some_and(|i| !self.in_sight(i)) {
            let mut seen = (0..self.drawn.0.len()).filter(|i| self.in_sight(*i));
            let to = if down { seen.next() } else { seen.next_back() };
            self.at = to.or(self.at);
        }
    }

    /// `v`: the selection starts at the focused line, else at the first line of the answer in
    /// sight, else at the first line in sight.
    pub(crate) fn select(&mut self) {
        let count = self.prompt.len() + self.answer.len();
        if self.from.is_some() || count == 0 {
            return;
        }
        let seen = |mut of: Range<usize>| of.find(|i| self.in_sight(*i));
        let i = (self.at.or_else(|| seen(self.prompt.len()..count)))
            .or_else(|| seen(0..count))
            .unwrap_or(0);
        if !self.in_sight(i) {
            self.top = self.drawn.0.get(i).map_or(0, |r| r.start);
            self.clamp();
        }
        (self.at, self.from) = (Some(i), Some(i));
    }

    /// The selected lines, from 0.
    pub(crate) fn chosen(&self) -> Option<Range<usize>> {
        let (a, b) = (self.from?, self.at?);
        Some(a.min(b)..a.max(b) + 1)
    }

    /// The text of the selected lines, as they are shown.
    pub(crate) fn chosen_text(&self) -> Option<Vec<String>> {
        let all = self.prompt.iter().chain(&self.answer);
        let of = self.chosen()?;
        Some(all.skip(of.start).take(of.len()).cloned().collect())
    }

    pub(crate) fn keys(&self, g: Grid, share: bool) -> String {
        let Some(chosen) = self.chosen() else {
            return words::KEYS_TURN.to_owned();
        };
        let what = match chosen.len() {
            1 => format!("{} grow it", theme::glyph(GROW)),
            n => format!("{n} lines"),
        };
        let share = if share { "s share · " } else { "" };
        if g.narrow {
            return format!("n note · {share}esc drop it");
        }
        format!("{what} · n save a note · {share}esc drop it")
    }
}

const GROW: Glyph = Glyph("↑↓", "^v");

/// The lit cell on a row that has none.
fn light(row: &mut L) {
    let blank = row.spans.first().map_or(0, |s| s.content.len());
    let mut lit = chrome::lead(true);
    lit.push(pad(blank.saturating_sub(MARGIN)));
    row.spans.splice(..1, lit);
}

/// Said text as lines, each cleaned on its own; numbered as the engine numbers them for
/// `/team share turn` (trimmed first).
fn lines(text: &str) -> Vec<String> {
    text.trim().lines().map(clean).collect()
}

// ---- the note's box and the asks ------------------------------------------------------------

/// `n`: the box of a note on a turn (§7.2), sent as `/note turn turn:<chat>/<n> <text>`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NoteForm {
    pub turn: String,
    pub n: u64,
    pub chat: String,
    pub text: String,
    /// How many selected lines the box was opened with (TT1).
    pub lines: usize,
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
            vec![styled(
                match self.lines {
                    0 => words::note_from(self.n, &self.chat),
                    lines => words::lines_from(lines, self.n, &self.chat),
                },
                Role::Ink,
            )],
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

/// The [`Confirm::key`] of Enter: it confirms only what was shown to its last line.
pub(crate) const ENTER: char = '\n';

/// An ask on the grid (keep, forget, an issue, what goes to the team): the engine's own words, the keys that confirm, and
/// Esc. `confirms` is empty when the engine refused: then the form only says why.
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
    /// The last line was on screen (set by the map's render).
    pub seen: bool,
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
            seen: false,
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
            seen: false,
            drawn: None,
            last_key: None,
        })
    }

    /// `/card new --forge --from <note>`'s view (0.3.2 FI2): the issue whole, as the engine says it.
    /// Its last line is the command to type: Enter sends that one, with the hash of this view.
    pub(crate) fn issue(text: &str, data: &Value, note: &str) -> Option<AskForm> {
        let hash = data["hash"].as_str()?;
        data["issue"].as_object()?;
        let (shown, _) = text.rsplit_once('\n')?;
        Some(AskForm {
            title: words::ISSUE,
            right: words::ISSUE_RIGHT,
            lines: said(shown),
            confirms: vec![Confirm {
                key: ENTER,
                name: "card",
                args: format!("new --forge --from {note} --yes {hash}"),
            }],
            keys: words::KEYS_ISSUE,
            top: 0,
            slow: true,
            seen: false,
            drawn: None,
            last_key: None,
        })
    }

    /// What `/team share` or `/team publish --view` says would leave, whole; Enter sends `args`.
    pub(crate) fn leaves(title: &'static str, shown: &str, args: String) -> AskForm {
        AskForm {
            title,
            right: words::ISSUE_RIGHT,
            lines: said(shown),
            confirms: vec![Confirm {
                key: ENTER,
                name: "team",
                args,
            }],
            keys: match title {
                words::SHARE => words::KEYS_SHARE,
                _ => words::KEYS_PUBLISH,
            },
            top: 0,
            slow: true,
            seen: false,
            drawn: None,
            last_key: None,
        }
    }

    /// The engine refused (the chat is open, a gate): its reason, and Esc.
    pub(crate) fn refused(title: &'static str, text: &str) -> AskForm {
        Self::told(title, words::REFUSED, text)
    }

    /// What the engine said, with nothing to confirm.
    pub(crate) fn told(title: &'static str, right: &'static str, text: &str) -> AskForm {
        AskForm {
            title,
            right,
            lines: said(text),
            confirms: Vec::new(),
            keys: words::KEYS_BACK,
            top: 0,
            slow: false,
            seen: false,
            drawn: None,
            last_key: None,
        }
    }

    /// The key row: Enter is named once it works.
    pub(crate) fn keys(&self) -> &'static str {
        match self.confirms.iter().any(|c| c.key == ENTER) && !self.seen {
            true => words::KEYS_READ_ON,
            false => self.keys,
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
            // A wrapped line keeps its indentation: a note's text never starts where the
            // engine's own sentences do.
            let text = l.trim_start_matches(' ');
            let indent = (l.len() - text.len()).min(g.measure() / 2);
            for p in wrap(text, g.measure() - indent) {
                out.push(Line::from(vec![pad(MARGIN + indent), styled(p, Role::Ink)]));
            }
        }
        out
    }
}

/// The engine's reply text, line by line, each cleaned after its indentation (it quotes a chat's
/// title and a note).
fn said(text: &str) -> Vec<String> {
    (text.lines())
        .map(|l| {
            let rest = l.trim_start_matches(' ');
            format!("{}{}", &l[..l.len() - rest.len()], clean(rest))
        })
        .collect()
}

/// `/team share turn`'s answer is about the lines chosen here: it numbers the turn of the chat
/// open in this window, which may not be the one being read.
pub(crate) fn same_lines(data: &Value, from: usize, chosen: &[String]) -> bool {
    let theirs = data["turn_lines"].as_array().map_or(&[][..], Vec::as_slice);
    let theirs = theirs.iter().skip(from).take(chosen.len());
    (theirs.map(|l| clean(s(&l["text"])))).eq(chosen.iter().cloned())
}

/// What the engine refused, under what was on screen: nothing was opened.
pub(crate) fn refusal(g: Grid, label: &str, text: &str) -> Vec<L> {
    let mark = Some(styled(theme::glyph(theme::FAIL), Role::Fail));
    let text = said(text).join(" ");
    let text = glyphs(&text).replace(theme::TRAIL.0, theme::glyph(theme::TRAIL));
    row(g, mark, label, vec![styled(text, Role::Ink)], vec![])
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
            lines: 0,
        };
        assert_eq!(f.args().as_deref(), Some("turn turn:s1/3 keep it"));
        f.text = "x".repeat(601);
        assert_eq!(f.args(), None);
        f.text = " ".into();
        assert_eq!(f.args(), None);
    }
}
