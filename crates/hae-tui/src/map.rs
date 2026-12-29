//! TD5, the map (docs/design/TUI-DESIGN.md §4.17-4.19): `/knowledge` as a place. The map is read,
//! not drawn: one page per thing, its relations as headed groups, each member with its origin
//! mark (blank: a fact; `@`: a person said it; `~` italic: the model proposed it), `›` where
//! Enter goes. The walk (↑↓ ← → Enter Backspace), the trail, find by name, the path between two
//! things, the lines a thing comes from, reject with undo and, at 110 columns or more, a glimpse
//! of where Enter leads. Every page comes from the engine's `/knowledge` replies (`page` beside
//! `answer`, hae-core `commands/knowledge.rs`); the first page and the Code and Documents pages
//! are made from the bare `/knowledge` reply (`top`, `sizes`, `links`, `within`), as the web
//! explorer does. Store text is untrusted: every label passes [`clean`]. Notes:
//! docs/design/notes/TD5.md.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use hae_protocol::Op;
use ratatui::Frame;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use serde_json::Value;
use unicode_width::UnicodeWidthStr;

use crate::AppState;
use crate::chats::{self, AskForm, CONV, NoteForm, Record, TurnView, words};
use crate::chrome::{
    self, Grid, L, MARGIN, cut, lead, lr, pad, pad_to, place, styled, width, wrap,
};
use crate::theme::{self, Glyph, Role};

/// A reject is sent this long after `x`; `u` takes it back until then.
pub(crate) const UNDO: Duration = Duration::from_secs(5);
/// T61-004 (T59-006's rule): a forget is confirmed only this long after its ask was drawn and
/// after the key before.
pub(crate) const ASK_SETTLE: Duration = Duration::from_millis(300);
/// At this width and more the page has a second column: a glimpse of where Enter leads.
pub(crate) const GLIMPSE: usize = 110;
const ARROWS: Glyph = Glyph("↑↓", "up/down");
const RIGHT: Glyph = Glyph("→", ">");
const LEFT: Glyph = Glyph("←", "<");
/// `more` asks for this many members of a group (the engine's maximum).
const MORE_ALL: u32 = 200;
/// The pages made here, never asked of the engine.
const CODE: &str = "@code";
const DOCS: &str = "@docs";

/// Where a row comes from (§4.17).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mark {
    /// Read from the files, git or the session record: no mark.
    #[default]
    Fact,
    /// Said by a person (the lead's concept, a directive, a pin): `@`.
    Person,
    /// Proposed by the model: `~`, italic.
    Model,
}

impl Mark {
    fn parse(v: &Value) -> Mark {
        match v.as_str() {
            Some("model") => Mark::Model,
            Some("person") => Mark::Person,
            _ => Mark::Fact,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Member {
    /// The store id (what `/knowledge reject` takes).
    pub id: Option<i64>,
    /// Where Enter goes: an engine key, [`CODE`]/[`DOCS`], or nowhere.
    pub to: Option<String>,
    /// The key, for `o`, `c` and `p` (also when Enter leads nowhere).
    pub key: Option<String>,
    pub name: String,
    pub meta: String,
    pub mark: Mark,
    /// The evidence path, for `c`.
    pub path: Option<String>,
    pub rejected: bool,
    /// CH6: ranged right on the name's line (a chat's day).
    pub day: String,
    /// CH6: lines under the name, whole (a chat's counts, the lines a turn changed): drawn
    /// instead of `meta` when there are any.
    pub under: Vec<String>,
    /// CH6: the turn `o` reads and `n` saves a note on (`turn:<chat>/<n>`).
    pub turn: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Group {
    pub verb: String,
    pub total: u64,
    pub members: Vec<Member>,
    /// The `/knowledge more` arguments that list the whole group, when some are not shown.
    pub more: Option<String>,
    /// CH6: quiet sentences after the members (`now: …`, `unknown: …`), never selectable.
    pub after: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Page {
    pub key: Option<String>,
    pub id: Option<i64>,
    pub name: String,
    pub kind: String,
    pub mark: Mark,
    /// Where it comes from, as one quiet sentence.
    pub place: String,
    /// TT1: a chat's work record, as the engine says it; its own line under `place`.
    pub record: Option<Record>,
    /// The node's own text (model or project text: drawn behind the gutter).
    pub text: String,
    pub groups: Vec<Group>,
}

/// A row Enter can act on: a member, or the "N more" row of a group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    Member(usize, usize),
    More(usize),
}

impl Page {
    fn items(&self) -> Vec<Item> {
        let mut out = Vec::new();
        for (g, grp) in self.groups.iter().enumerate() {
            out.extend((0..grp.members.len()).map(|m| Item::Member(g, m)));
            if grp.more.is_some() {
                out.push(Item::More(g));
            }
        }
        out
    }

    fn member(&self, sel: usize) -> Option<&Member> {
        match self.items().get(sel)? {
            Item::Member(g, m) => Some(&self.groups[*g].members[*m]),
            Item::More(_) => None,
        }
    }
}

/// One page of the walk: the page, the selection on it, and the verb that led here.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Stop {
    pub page: Page,
    pub sel: usize,
    pub verb: String,
}

/// The path between two things (§4.19): the ladder and the verbs between its steps.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PathView {
    pub from: String,
    pub to: String,
    pub steps: Vec<Member>,
    pub verbs: Vec<String>,
    pub sel: usize,
}

/// The lines a thing comes from (`o`), read only.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Lines {
    pub at: String,
    pub lines: Vec<(u64, String)>,
    pub top: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Mode {
    Walk,
    /// Typing a name; Enter lands on its page.
    Find(String),
    /// Typing the other end of a path from `from` (a key).
    PathTo {
        from: String,
        name: String,
        text: String,
    },
    Path(PathView),
    Lines(Lines),
    Keys,
    /// CH6: a turn read in full (`o` on a turn).
    Turn(TurnView),
    /// CH6: the box of a note on a turn (`n`).
    Note(NoteForm),
    /// CH6: the engine's ask on the grid (keep, forget, an issue), or its refusal.
    Ask(AskForm),
}

/// What a `/knowledge` reply in flight is for, in send order (one reply per op).
#[derive(Clone, Debug, PartialEq)]
enum Want {
    Open {
        verb: String,
    },
    Find {
        text: String,
    },
    FindHits {
        text: String,
    },
    Glimpse {
        key: String,
    },
    More {
        verb: String,
    },
    Path,
    Show {
        at: String,
    },
    Reject {
        name: String,
    },
    Me,
    /// TD7: the page on screen again, after the store changed.
    Reload,
    /// TD7: the bare `/knowledge` again, for the first page.
    Overview,
    /// CH6: `/knowledge chats`: the Conversations page, pushed with its verb or read again.
    Chats {
        verb: Option<String>,
    },
    /// CH6: `/knowledge show turn:…`.
    Turn {
        of: Option<u64>,
    },
    /// CH6: `/knowledge made <key>`: the `made in` group of that page.
    Made {
        key: String,
    },
    /// CH6: `/note keep <key>` (the view), `/knowledge forget <chat>` (the ask).
    Keep,
    Forget,
    /// CH6: a confirmed act's reply (`forgot`: a chat is gone, so are its pages).
    Done {
        forgot: bool,
    },
    /// CH6: a note saved.
    Saved,
    /// FI2: `/card new --forge --from <note>` (the view), and the issue's one attempt.
    Issue {
        note: String,
    },
    /// TT1: `/note show <note>`: whether it already is a card or an issue, before its view.
    Linked {
        note: String,
    },
    /// TT1: `/team`: what this person may share, once per map.
    Sharing,
    /// TT1: what `/team share` or `/team publish --view` says would leave; `args` sends it (with
    /// the view's hash, when it has one). `lines`: the lines chosen in a turn and their place.
    View {
        title: &'static str,
        args: String,
        lines: Option<(usize, Vec<String>)>,
    },
    /// The one attempt of what an ask on Enter sent (an issue, a piece, a record): its title and
    /// its args.
    Sent(&'static str, String),
}

/// Which row `x` is on.
#[derive(Clone, Copy)]
enum At {
    Member(usize, usize),
    Step(usize),
    Nothing,
}

/// A reject waiting out its undo.
#[derive(Clone, Debug, PartialEq)]
struct Undo {
    id: i64,
    name: String,
    at: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scope {
    Project,
    Me,
    Team,
}

/// The open map.
pub(crate) struct MapPlace {
    /// The bare `/knowledge` reply: the first page and the Code and Documents pages.
    overview: Value,
    project: String,
    /// Unix seconds now, for "read 2 min ago" (a test sets it).
    pub(crate) now: u64,
    pub(crate) stack: Vec<Stop>,
    pub(crate) mode: Mode,
    pub(crate) scope: Scope,
    /// What the key row says once (an answer, an error), until the next key.
    pub(crate) note: Option<String>,
    /// The ops in flight and the command each was sent as (a reply names its command).
    wants: VecDeque<(&'static str, Want)>,
    outbox: VecDeque<(&'static str, String, Want)>,
    cache: HashMap<String, Page>,
    undo: Option<Undo>,
    /// The last frame was wide enough for the glimpse.
    wide: bool,
    /// TD7: the store changed while the map was open; the page on screen is read again.
    pub(crate) stale: bool,
    /// CH6: where Esc in the note's box returns (the turn it was opened from).
    behind: Option<Box<Mode>>,
    /// TT1: whether notes, and lines of a turn, may be shared (`None`: not asked yet). It only
    /// says whether the key row names `s`: the engine decides.
    share: Option<(bool, bool)>,
    /// TT1: what the engine refused to share or publish (a label and its sentence), drawn under
    /// the body until the next key.
    refused: Option<(&'static str, String)>,
}

/// Store text as the screen may draw it: control characters made visible (T45 rules), the
/// gutter glyph drawn `|`, on one line.
pub(crate) fn clean(text: &str) -> String {
    hae_protocol::visible(&text.replace(['\n', '\r'], " ")).replace(theme::GUTTER.0, "|")
}

fn n(v: &Value) -> u64 {
    v.as_u64().unwrap_or(0)
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

/// A number with thousands separators, as the design writes them (`9,412`).
pub(crate) fn count(x: u64) -> String {
    let d = x.to_string();
    let mut out = String::new();
    for (i, c) in d.chars().enumerate() {
        if i > 0 && (d.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn plural(x: u64, one: &str, many: &str) -> String {
    format!("{} {}", count(x), if x == 1 { one } else { many })
}

/// A relation in words, by direction (the web explorer's table, `data.ts::REL_NAME`, with the
/// design's "holds", "touched in", "is about").
pub(crate) fn rel_words(relation: &str, outgoing: bool) -> String {
    let (o, i) = match relation {
        "contains" => ("holds", "part of"),
        "defines" => ("defines", "defined in"),
        "calls" => ("calls", "is called by"),
        "references" => ("mentions", "mentioned in"),
        "imports" => ("imports", "imported by"),
        "configures" => ("configures", "configured by"),
        "touches" => ("touched", "touched in"),
        "ran" => ("ran", "run in"),
        "about" => ("is about", "talked about in"),
        "records" => ("records", "recorded in"),
        "supports" => ("cites", "cited by"),
        "groups" => ("groups", "grouped in"),
        "supersedes" => ("supersedes", "superseded by"),
        "same_as" => ("same as", "same as"),
        "depends_on" => ("depends on", "used by"),
        "member_of" => ("member of", "has member"),
        "has_account" => ("has account", "account of"),
        "hosted_on" => ("hosted on", "hosts"),
        "in_repository" => ("in repository", "holds"),
        "targets" => ("targets", "targeted by"),
        "closes" => ("closes", "closed by"),
        "works_on" => ("works on", "worked on by"),
        "links" => ("on card", "linked from"),
        "authored" => ("authored", "authored by"),
        "applies_to" => ("applies to", "under directive"),
        "pinned" => ("pinned", "pinned by"),
        other => return other.replace('_', " "),
    };
    (if outgoing { o } else { i }).to_owned()
}

/// The last part of a path.
fn file(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Where a member is, short: `:40` on its own file's page, `retry.rs:40` elsewhere, the session
/// or the commit.
fn meta_of(m: &Value, here: Option<&str>) -> String {
    let detail = clean(s(&m["detail"]).trim()).replace('_', " ");
    // T101-001: what the link rests on says more than where the thing is.
    if let Some(why) = m["why"].as_str() {
        return format!("{detail}, {}", clean(why));
    }
    let ev = &m["evidence"];
    let mut out = match (ev["path"].as_str(), ev["start"].as_u64()) {
        (Some(p), Some(start)) if Some(p) == here => format!("{detail} :{start}"),
        (Some(p), Some(start)) => format!("{detail}, {}:{start}", clean(file(p))),
        (Some(p), None)
            if !matches!(
                s(&m["kind"]),
                "file" | "document" | "module" | "package" | "doc_area"
            ) =>
        {
            format!("{detail}, {}", clean(file(p)))
        }
        _ => match (ev["session"].as_str(), ev["commit"].as_str()) {
            (Some(session), _) => {
                let short: String = session.chars().take(8).collect();
                let lead = if detail == "session" {
                    String::new()
                } else {
                    format!("{detail}, ")
                };
                format!("{lead}session {}", clean(&short))
            }
            (_, Some(c)) => {
                let short: String = c.chars().take(7).collect();
                format!("{detail} {}", clean(&short))
            }
            _ => detail,
        },
    };
    if let Some(author) = m["author"].as_str() {
        out.push_str(&format!(", {}", clean(file(author))));
    }
    out
}

fn member_of(m: &Value, here: Option<&str>) -> Member {
    let key = m["key"].as_str().map(str::to_owned);
    Member {
        id: m["id"].as_i64(),
        to: key.clone().filter(|_| m["leads"].as_bool().unwrap_or(true)),
        key,
        name: clean(s(&m["label"])),
        meta: meta_of(m, here),
        mark: Mark::parse(&m["mark"]),
        path: m["evidence"]["path"].as_str().map(clean),
        rejected: false,
        ..Member::default()
    }
}

/// Where a page's thing comes from, as the quiet line under its name.
fn place_of(node: &Value, mark: Mark) -> String {
    let ev = &node["evidence"];
    let mut parts: Vec<String> = Vec::new();
    if let Some(p) = ev["path"].as_str() {
        parts.push(clean(p));
        if let (Some(a), Some(b)) = (ev["start"].as_u64(), ev["end"].as_u64())
            && b >= a
        {
            parts.push(plural(b - a + 1, "line", "lines"));
        }
    } else if let Some(c) = ev["commit"].as_str() {
        parts.push(format!(
            "commit {}",
            clean(&c.chars().take(7).collect::<String>())
        ));
    } else if let Some(session) = ev["session"].as_str() {
        parts.push(format!("session {}", clean(session)));
    }
    parts.push(match mark {
        Mark::Model => "proposed by the model".to_owned(),
        Mark::Person => match node["author"].as_str() {
            Some(a) => format!("said by {}", clean(file(a))),
            None => "said by a person".to_owned(),
        },
        Mark::Fact => match s(&node["kind"]) {
            "conversations" | "session" | "turn" | "call" | "verdict" | "message" => {
                "from the session record".to_owned()
            }
            "commit" | "history" => "read from git".to_owned(),
            _ => "read from the files".to_owned(),
        },
    });
    parts.join(", ")
}

/// A page from a reply's `page` (`open` and `more`).
pub(crate) fn page_of(data: &Value) -> Option<Page> {
    let p = data.get("page")?;
    let node = p.get("node")?;
    let key = node["key"].as_str().map(str::to_owned);
    let here = node["evidence"]["path"].as_str();
    let mark = Mark::parse(&node["mark"]);
    let groups = (p["groups"].as_array()?.iter())
        .map(|g| {
            let members: Vec<Member> = (g["members"].as_array().into_iter().flatten())
                .map(|m| member_of(m, here))
                .collect();
            let (relation, outgoing) = (s(&g["relation"]), g["outgoing"].as_bool().unwrap_or(true));
            let verb = match g["kind"].as_str() {
                Some("dependency") => "depends on".to_owned(),
                _ => rel_words(relation, outgoing),
            };
            let total = n(&g["total"]).max(members.len() as u64);
            let more = (total > members.len() as u64 && p.get("offset").is_none())
                .then(|| key.clone())
                .flatten()
                .map(|k| {
                    let mut args = format!("more {k} {relation}");
                    if !outgoing {
                        args.push_str(" --in");
                    }
                    if let Some(kind) = g["kind"].as_str() {
                        args.push_str(&format!(" --kind {kind}"));
                    }
                    args + &format!(" --limit {MORE_ALL}")
                });
            Group {
                verb,
                total,
                members,
                more,
                after: Vec::new(),
            }
        })
        .collect();
    Some(Page {
        id: node["id"].as_i64(),
        name: clean(s(&node["label"])),
        kind: clean(s(&node["detail"])).replace('_', " "),
        place: place_of(node, mark),
        record: None,
        text: clean(s(&node["text"])),
        mark,
        key,
        groups,
    })
}

/// [`page_of`], and a chat's page drawn as a chat's (CH6, [`chats::chat_page`]).
fn page_from(data: &Value) -> Option<Page> {
    let page = page_of(data)?;
    if page.key.as_deref().is_some_and(|k| k.starts_with("ses:")) {
        return Some(chats::chat_page(page, data));
    }
    Some(page)
}

/// The first line of a reply, cleaned: what the key row says once.
fn first_line(text: &str) -> String {
    clean(text.lines().next().unwrap_or_default())
}

/// A page listing what a reply's `page.members` holds (find, an ambiguous name).
fn list_page(name: &str, verb: &str, data: &Value) -> Option<Page> {
    let members: Vec<Member> = (data["page"]["members"].as_array()?.iter())
        .map(|m| Member {
            // every hit opens its own page
            to: m["key"].as_str().map(str::to_owned),
            ..member_of(m, None)
        })
        .collect();
    Some(Page {
        key: None,
        id: None,
        name: name.to_owned(),
        kind: "found".to_owned(),
        mark: Mark::Fact,
        place: String::new(),
        record: None,
        text: String::new(),
        groups: vec![Group {
            verb: verb.to_owned(),
            total: members.len() as u64,
            members,
            more: None,
            after: Vec::new(),
        }],
    })
}

/// The concept a level-0 key belongs to (the web explorer's `conceptOfKey`): through `within`,
/// then by its prefix.
fn concept_of(key: &str, within: &Value) -> Option<&'static str> {
    let mut k = key.to_owned();
    for _ in 0..32 {
        match k.as_str() {
            "conv:." => return Some("conv:."),
            "history:." => return Some("history:."),
            "examples:." => return Some("examples:."),
            _ => {}
        }
        match within[&k].as_str() {
            Some(up) => k = up.to_owned(),
            None => break,
        }
    }
    let (prefix, _) = k.split_once(':')?;
    Some(match prefix {
        "pkg" => CODE,
        "docarea" => DOCS,
        "topic" => "conv:.",
        _ => return None,
    })
}

fn concept_name(c: &str) -> &'static str {
    match c {
        CODE => "Code",
        DOCS => "Documents",
        "conv:." => "Conversations",
        "history:." => "History",
        _ => "Examples",
    }
}

/// What two concepts do to each other, in words (`Conversations touched Code`).
fn link_verb(relation: &str) -> String {
    match relation {
        "touches" => "touched".into(),
        "references" => "mention".into(),
        "calls" => "call".into(),
        "imports" => "import".into(),
        "about" => "are about".into(),
        "supports" => "cite".into(),
        "records" => "record".into(),
        "configures" => "configure".into(),
        "groups" => "group".into(),
        "supersedes" => "supersede".into(),
        other => other.replace('_', " "),
    }
}

/// "2 min ago", "3 hours ago", "4 days ago".
pub(crate) fn ago(now: u64, then: u64) -> String {
    let d = now.saturating_sub(then);
    match d {
        0..60 => "just now".to_owned(),
        60..3_600 => format!("{} min ago", d / 60),
        3_600..86_400 => plural(d / 3_600, "hour ago", "hours ago"),
        _ => plural(d / 86_400, "day ago", "days ago"),
    }
}

impl MapPlace {
    /// The map on the bare `/knowledge` reply's `data`; `None` when it is not one.
    pub(crate) fn from_overview(data: &Value, project: &str) -> Option<MapPlace> {
        data.get("map")?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let mut map = MapPlace {
            overview: data.clone(),
            project: clean(project),
            now,
            stack: Vec::new(),
            mode: Mode::Walk,
            scope: Scope::Project,
            note: None,
            wants: VecDeque::new(),
            outbox: VecDeque::new(),
            cache: HashMap::new(),
            undo: None,
            wide: false,
            stale: false,
            behind: None,
            share: None,
            refused: None,
        };
        map.stack.push(Stop {
            page: map.root(),
            sel: 0,
            verb: String::new(),
        });
        Some(map)
    }

    /// The level-0 keys of `top` that belong to `concept`.
    fn top_of(&self, concept: &str) -> Vec<&Value> {
        let within = &self.overview["within"];
        (self.overview["top"].as_array().into_iter().flatten())
            .filter(|t| t["key"].as_str().and_then(|k| concept_of(k, within)) == Some(concept))
            .filter(|t| !matches!(s(&t["key"]), "conv:." | "history:." | "examples:."))
            .collect()
    }

    fn size(&self, key: &str) -> u64 {
        n(&self.overview["sizes"][key])
    }

    /// The first page: the project, its five concepts and where they meet (§4.17).
    fn root(&self) -> Page {
        let o = &self.overview;
        let stats = &o["map"];
        let commits = self.size("history:.");
        let mut place = format!(
            "{} from {}, {} and {}",
            plural(n(&stats["nodes"]), "thing", "things"),
            plural(n(&stats["files"]), "file", "files"),
            plural(commits, "commit", "commits"),
            plural(n(&stats["sessions"]), "session", "sessions"),
        );
        if let Some(at) = stats["last_build_at"].as_u64() {
            place.push_str(&format!("; read {}", ago(self.now, at)));
        }
        let has = |k: &str| o["sizes"].get(k).is_some();
        let (code, docs) = (self.top_of(CODE), self.top_of(DOCS));
        let things = |v: &[&Value]| -> u64 { v.iter().map(|t| self.size(s(&t["key"])) + 1).sum() };
        let concept = |name: &str, meta: String, to: Option<&str>| Member {
            id: None,
            to: to.map(str::to_owned),
            key: to.filter(|k| !k.starts_with('@')).map(str::to_owned),
            name: name.to_owned(),
            meta,
            mark: Mark::Fact,
            path: None,
            rejected: false,
            ..Member::default()
        };
        let examples = (o["within"].as_object().into_iter().flatten())
            .filter(|(_, up)| up.as_str() == Some("examples:."))
            .count() as u64;
        let holds = vec![
            concept(
                "Code",
                format!(
                    "{}, {}",
                    plural(code.len() as u64, "package", "packages"),
                    plural(things(&code), "thing", "things")
                ),
                (!code.is_empty()).then_some(CODE),
            ),
            concept(
                "Documents",
                format!(
                    "{}, {}",
                    plural(docs.len() as u64, "document area", "document areas"),
                    plural(things(&docs), "thing", "things")
                ),
                (!docs.is_empty()).then_some(DOCS),
            ),
            concept(
                "Conversations",
                plural(n(&stats["sessions"]), "session", "sessions"),
                has("conv:.").then_some("conv:."),
            ),
            concept(
                "History",
                plural(commits, "commit", "commits"),
                has("history:.").then_some("history:."),
            ),
            concept(
                "Examples",
                plural(examples, "fixture", "fixtures"),
                has("examples:.").then_some("examples:."),
            ),
        ];
        // Where they meet: the links between level-0 nodes, summed by concept and relation.
        let within = &o["within"];
        let mut meet: Vec<(String, String, String, u64)> = Vec::new();
        for l in o["links"].as_array().into_iter().flatten() {
            let rel = s(&l["relation"]);
            let (Some(a), Some(b)) = (
                concept_of(s(&l["from"]), within),
                concept_of(s(&l["to"]), within),
            ) else {
                continue;
            };
            if a == b || rel == "depends_on" {
                continue;
            }
            match meet.iter_mut().find(|m| m.0 == a && m.1 == b && m.2 == rel) {
                Some(m) => m.3 += n(&l["count"]),
                None => meet.push((a.into(), b.into(), rel.into(), n(&l["count"]))),
            }
        }
        meet.sort_by(|x, y| {
            y.3.cmp(&x.3)
                .then_with(|| (&x.0, &x.1, &x.2).cmp(&(&y.0, &y.1, &y.2)))
        });
        let meet: Vec<Member> = meet
            .into_iter()
            .map(|(a, b, rel, c)| Member {
                id: None,
                to: None,
                key: None,
                name: format!(
                    "{} {} {}",
                    concept_name(&a),
                    link_verb(&rel),
                    concept_name(&b)
                ),
                meta: plural(c, "link", "links"),
                // the relations a model may create (and topics, which a model names)
                mark: if matches!(
                    rel.as_str(),
                    "supports" | "groups" | "supersedes" | "same_as" | "about"
                ) {
                    Mark::Model
                } else {
                    Mark::Fact
                },
                path: None,
                rejected: false,
                ..Member::default()
            })
            .collect();
        let mut groups = vec![Group {
            verb: "holds".into(),
            total: holds.len() as u64,
            members: holds,
            more: None,
            after: Vec::new(),
        }];
        if !meet.is_empty() {
            groups.push(Group {
                verb: "where they meet".into(),
                total: meet.len() as u64,
                members: meet,
                more: None,
                after: Vec::new(),
            });
        }
        Page {
            key: None,
            id: None,
            name: self.project.clone(),
            kind: "project".into(),
            mark: Mark::Fact,
            place,
            record: None,
            text: String::new(),
            groups,
        }
    }

    /// The Code or Documents page, from `top`.
    fn concept_page(&self, which: &str) -> Page {
        let members: Vec<Member> = self
            .top_of(which)
            .into_iter()
            .map(|t| {
                let key = s(&t["key"]).to_owned();
                Member {
                    id: t["id"].as_i64(),
                    to: Some(key.clone()),
                    meta: plural(self.size(&key), "thing", "things"),
                    name: clean(t["display"].as_str().unwrap_or(s(&t["label"]))),
                    mark: Mark::parse(&Value::from(match s(&t["origin"]) {
                        "model" => "model",
                        "user" => "person",
                        _ => "fact",
                    })),
                    path: None,
                    rejected: false,
                    key: Some(key),
                    ..Member::default()
                }
            })
            .collect();
        let (name, place) = if which == CODE {
            ("Code", "packages, their modules, files and symbols")
        } else {
            (
                "Documents",
                "Markdown documents by folder, with their headings",
            )
        };
        Page {
            key: None,
            id: None,
            name: name.into(),
            kind: "concept".into(),
            mark: Mark::Fact,
            place: place.into(),
            record: None,
            text: String::new(),
            groups: vec![Group {
                verb: "holds".into(),
                total: members.len() as u64,
                members,
                more: None,
                after: Vec::new(),
            }],
        }
    }

    fn here(&self) -> &Stop {
        self.stack
            .last()
            .expect("the map always has its first page")
    }

    fn here_mut(&mut self) -> &mut Stop {
        self.stack
            .last_mut()
            .expect("the map always has its first page")
    }

    fn selected(&self) -> Option<&Member> {
        let stop = self.here();
        stop.page.member(stop.sel)
    }

    /// A `/knowledge` op, remembered so its reply finds its way back.
    fn send(&mut self, args: String, want: Want) -> Option<Op> {
        self.send_to("knowledge", args, want)
    }

    /// CH6: an op of another engine command (`/note`), remembered the same way.
    fn send_to(&mut self, name: &'static str, args: String, want: Want) -> Option<Op> {
        self.wants.push_back((name, want));
        Some(Op::Command {
            name: name.into(),
            args,
        })
    }

    fn push(&mut self, page: Page, verb: String) {
        if let Some(k) = &page.key {
            self.cache.insert(k.clone(), page.clone());
        }
        self.stack.push(Stop { page, sel: 0, verb });
        self.mode = Mode::Walk;
    }

    /// Go where `to` leads: a page made here, a cached page, or one asked of the engine.
    fn go(&mut self, to: &str, verb: String) -> Option<Op> {
        match to {
            // CH6: the Conversations concept is the list of chats, read fresh each time
            CONV => self.send("chats --json".into(), Want::Chats { verb: Some(verb) }),
            CODE | DOCS => {
                let page = self.concept_page(to);
                self.push(page, verb);
                None
            }
            key => match self.cache.get(key).cloned() {
                Some(page) => {
                    self.push(page, verb);
                    None
                }
                None => self.send(format!("open {key}"), Want::Open { verb }),
            },
        }
    }

    /// TD7: open the page of `key` as the first step (Enter on a person or a card in `/team`).
    pub(crate) fn open_at(&mut self, key: String) {
        self.outbox.push_back((
            "knowledge",
            format!("open {key}"),
            Want::Open {
                verb: String::new(),
            },
        ));
    }

    /// Show an ask; over a turn being read, Esc goes back to the turn.
    fn ask(&mut self, a: AskForm) {
        let under = std::mem::replace(&mut self.mode, Mode::Ask(a));
        match under {
            Mode::Turn(_) => self.behind = Some(Box::new(under)),
            Mode::Walk => self.behind = None,
            _ => {}
        }
    }

    /// An issue's view or attempt is on its way: a second one could open it twice.
    fn issue_waits(&self) -> bool {
        self.waits_for("card") || self.outbox.iter().any(|(name, ..)| *name == "card")
    }

    /// TT1: ask the engine what would leave. One at a time: the team's answers can come out of
    /// order, and a view must not be taken for the answer of an attempt.
    fn ask_view(
        &mut self,
        title: &'static str,
        view: String,
        args: String,
        lines: Option<(usize, Vec<String>)>,
    ) -> Option<Op> {
        if self.waits_for("team") {
            self.note = Some(words::TEAM_WAITS.into());
            return None;
        }
        self.note = Some(words::SHARE_ASKS.into());
        self.send_to("team", view, Want::View { title, args, lines })
    }

    /// TT1: the map closes with `/team` asked for its own use: its answer is not the Team place.
    fn left_team(&self) -> bool {
        self.wants.iter().any(|(_, w)| *w == Want::Sharing)
    }

    /// A reply of command `name` is the map's: an op in flight was sent as it.
    pub(crate) fn waits_for(&self, name: &str) -> bool {
        self.wants.iter().any(|(n, _)| *n == name)
    }

    /// A reply to the oldest of the map's own ops sent as `name`: an issue on its way (FI2) can
    /// take 20 seconds, and the pages opened meanwhile answer before it.
    pub(crate) fn reply(&mut self, name: &str, text: &str, is_error: bool, data: &Value) {
        let at = self.wants.iter().position(|(n, _)| *n == name);
        let Some((_, want)) = at.and_then(|at| self.wants.remove(at)) else {
            return;
        };
        let kind = s(&data["answer"]["kind"]);
        if is_error {
            match want {
                Want::Glimpse { .. } | Want::Made { .. } => {}
                Want::Forget => self.ask(AskForm::refused(words::FORGET, text)),
                // The attempt's answer is shown wherever the person went: it may say that the
                // issue is there.
                Want::Issue { .. } => {
                    self.note = None;
                    self.ask(AskForm::refused(words::ISSUE, text));
                }
                // T133-004: the record is not the one shown any more: it is shown again.
                Want::Sent(title, args) if text == hae_protocol::text::RECORD_CHANGED => {
                    let args = args.split(" --yes ").next().unwrap_or_default().to_owned();
                    self.mode = self.behind.take().map_or(Mode::Walk, |m| *m);
                    self.note = Some(first_line(text));
                    let view = format!("{args} --view");
                    let lines = None;
                    let want = Want::View { title, args, lines };
                    self.outbox.push_back(("team", view, want));
                }
                Want::Sent(title, _) => {
                    self.note = None;
                    self.ask(AskForm::refused(title, text));
                }
                Want::Sharing => self.share = Some((false, false)),
                Want::View { title, .. } => self.refuse(title, text),
                _ => self.note = Some(first_line(text)),
            }
            return;
        }
        match want {
            Want::Open { verb } => match (kind, page_from(data)) {
                (_, Some(page)) => {
                    self.ask_made(&page);
                    self.push(page, verb);
                }
                ("ambiguous", _) => {
                    let name = clean(s(&data["answer"]["name"]));
                    if let Some(page) = list_page(&name, "names", data) {
                        self.push(page, String::new());
                    }
                }
                _ => self.note = Some("nothing there any more".into()),
            },
            Want::Glimpse { key } => {
                if let Some(page) = page_from(data) {
                    self.cache.insert(key, page);
                }
            }
            Want::Find { text: name } => match (kind, page_from(data)) {
                (_, Some(page)) => self.push(page, "found".into()),
                ("ambiguous", _) => {
                    if let Some(page) = list_page(&clean(&name), "names", data) {
                        self.push(page, "found".into());
                    }
                }
                // not a name: the words, ranked
                _ => self.outbox.push_back((
                    "knowledge",
                    format!("find {name}"),
                    Want::FindHits { text: name },
                )),
            },
            Want::FindHits { text: name } => match list_page(&clean(&name), "found", data) {
                Some(page) if !page.groups[0].members.is_empty() => {
                    self.push(page, "found".into());
                }
                _ => self.note = Some(format!("nothing named {}", clean(&name))),
            },
            Want::More { verb } => {
                if let Some(mut page) = page_of(data) {
                    // a listing is its own stop: not the page of that key
                    page.key = None;
                    self.stack.push(Stop { page, sel: 0, verb });
                }
            }
            Want::Path => {
                let p = &data["page"];
                let steps: Vec<Member> = (p["steps"].as_array().into_iter().flatten())
                    .map(|m| Member {
                        to: m["key"].as_str().map(str::to_owned),
                        ..member_of(m, None)
                    })
                    .collect();
                if kind != "path" || steps.is_empty() {
                    self.note = Some("no path between them within 6 steps".into());
                    return;
                }
                let verbs = (p["hops"].as_array().into_iter().flatten())
                    .map(|h| rel_words(s(&h["relation"]), h["forward"].as_bool().unwrap_or(true)))
                    .collect();
                let (from, to) = (steps[0].name.clone(), steps[steps.len() - 1].name.clone());
                self.mode = Mode::Path(PathView {
                    from,
                    to,
                    steps,
                    verbs,
                    sel: 0,
                });
            }
            Want::Show { at } => {
                let lines = (data["show"]["lines"].as_array().into_iter().flatten())
                    .map(|l| (n(&l["n"]), clean(s(&l["text"]))))
                    .collect();
                self.mode = Mode::Lines(Lines { at, lines, top: 0 });
            }
            Want::Reject { name } => {
                self.note = Some(format!("rejected {name}"));
                self.cache.clear();
            }
            Want::Reload => {
                if let Some(page) = page_from(data) {
                    self.ask_made(&page);
                    let stop = self.here_mut();
                    stop.sel = stop.sel.min(page.items().len().saturating_sub(1));
                    stop.page = page;
                }
            }
            Want::Overview => {
                if data.get("map").is_some() {
                    self.overview = data.clone();
                    let root = self.root();
                    let stop = &mut self.stack[0];
                    stop.sel = stop.sel.min(root.items().len().saturating_sub(1));
                    stop.page = root;
                }
            }
            Want::Chats { verb } => {
                let page = chats::chats_page(text, data, &self.project);
                match verb {
                    Some(verb) => self.push(page, verb),
                    None => {
                        let stop = self.here_mut();
                        if stop.page.key.as_deref() == Some(CONV) {
                            stop.sel = stop.sel.min(page.items().len().saturating_sub(1));
                            stop.page = page;
                        }
                    }
                }
            }
            Want::Turn { of } => match TurnView::of(data, of) {
                Some(t) => self.mode = Mode::Turn(t),
                None => self.note = Some(first_line(text)),
            },
            Want::Made { key } => {
                let Some(group) = chats::made_group(data) else {
                    return;
                };
                let add = |page: &mut Page, sel: Option<&mut usize>| {
                    if page.groups.first().is_some_and(|g| g.verb == group.verb) {
                        page.groups.remove(0);
                    }
                    page.groups.insert(0, group.clone());
                    if let Some(sel) = sel.filter(|s| **s > 0) {
                        *sel += group.members.len();
                    }
                };
                if let Some(page) = self.cache.get_mut(&key) {
                    add(page, None);
                }
                for stop in &mut self.stack {
                    if stop.page.key.as_deref() == Some(key.as_str()) {
                        add(&mut stop.page, Some(&mut stop.sel));
                    }
                }
            }
            Want::Keep => match AskForm::keep(text, data) {
                Some(a) => self.ask(a),
                None => self.note = Some(first_line(text)),
            },
            Want::Forget => match AskForm::forget(text, data) {
                Some(a) => self.ask(a),
                None => self.note = Some(first_line(text)),
            },
            // An ask Enter answers comes up only where the person waits for it.
            Want::Issue { note } if self.mode == Mode::Walk => {
                match AskForm::issue(text, data, &note) {
                    Some(a) => {
                        self.note = None;
                        self.mode = Mode::Ask(a);
                    }
                    None => self.note = Some(first_line(text)),
                }
            }
            Want::Issue { .. } => {}
            Want::Sent(title, _) => {
                self.note = None;
                let right = match title {
                    words::ISSUE => words::OPENED,
                    _ => "",
                };
                self.ask(AskForm::told(title, right, text));
                if let Some(Mode::Turn(t)) = self.behind.as_deref_mut() {
                    t.from = None;
                }
                self.cache.clear();
                self.stale = true;
            }
            Want::Linked { note } => match data["card"].as_str() {
                Some(card) => self.note = Some(clean(&words::already(card))),
                None if self.mode == Mode::Walk && !self.issue_waits() => {
                    let args = format!("new --forge --from {note}");
                    self.outbox.push_back(("card", args, Want::Issue { note }));
                }
                None => {}
            },
            Want::Sharing => {
                let level = s(&data["chats_share"]);
                let lines = level == "excerpts" && data["chats_excerpts"] == true;
                self.share = Some((matches!(level, "notes" | "excerpts"), lines));
            }
            // As for an issue: the form comes up only where the person waits for it.
            Want::View { title, args, lines } => {
                let wanted = match &self.mode {
                    Mode::Walk => lines.is_none(),
                    Mode::Turn(t) => t.chosen_text() == lines.as_ref().map(|(_, l)| l.clone()),
                    _ => false,
                };
                if !wanted {
                    return;
                }
                if lines.is_some_and(|(from, l)| !chats::same_lines(data, from, &l)) {
                    return self.refuse(title, words::NOT_THIS_CHAT);
                }
                self.note = None;
                let form = match (title, data["hash"].as_str(), text.rsplit_once('\n')) {
                    // T133-004: bound to what is drawn; with no hash the engine refuses.
                    (words::PUBLISH, hash, _) => {
                        let hash = hash.unwrap_or("-");
                        AskForm::leaves(title, text, format!("{args} --yes {hash}"))
                    }
                    // the last line is the command to type, which Enter sends
                    (_, Some(hash), Some((shown, _))) => {
                        AskForm::leaves(title, shown, format!("{args} --yes {hash}"))
                    }
                    _ => return self.refuse(title, text),
                };
                self.ask(form);
            }
            Want::Done { forgot } => {
                self.note = Some(first_line(text));
                self.mode = Mode::Walk;
                self.cache.clear();
                if forgot {
                    // the chat's pages are gone with it
                    while self.stack.len() > 1
                        && (self.here().page.key.as_deref())
                            .is_some_and(|k| k.starts_with("ses:") || k.starts_with("turn:"))
                    {
                        self.stack.pop();
                    }
                }
                self.stale = true;
            }
            Want::Saved => {
                self.note = Some(first_line(text));
                self.mode = self.behind.take().map_or(Mode::Walk, |m| *m);
                if let Mode::Turn(t) = &mut self.mode {
                    t.from = None;
                }
                self.cache.clear();
                self.stale = true;
            }
            Want::Me => {
                // What tells two folders of one name apart, when the engine gives it (T97-002).
                let shown = |p: &Value| clean(s(p.get("display").unwrap_or(&p["name"])));
                let rows = |key: &str| data[key].as_array().into_iter().flatten();
                // T101-003: a link joins repositories, or folders without one.
                let called = |id: &Value| {
                    let folder = || rows("projects").find(|p| p["hash"] == *id).map(shown);
                    (rows("repositories").find(|r| r["key"] == *id))
                        .map(|r| clean(s(&r["label"])))
                        .or_else(folder)
                        .unwrap_or_else(|| clean(s(id)))
                };
                // T97-007: the links the web's Me map draws. A library both declare is in
                // `/knowledge me`'s text.
                let links = rows("links")
                    .filter_map(|l| {
                        let (from, to) = (called(&l["from"]), called(&l["to"]));
                        let label = clean(s(&l["label"]));
                        match s(&l["why"]) {
                            "uses" => Some(format!("{from} uses {to}: {label}")),
                            "mentions" => Some(format!("{from} names {to} in {label}")),
                            _ => None,
                        }
                    })
                    .collect();
                let gone = |p: &Value| p["missing"].as_bool() == Some(true);
                let member = |name: String, meta: String| Member {
                    name,
                    meta,
                    mark: Mark::Fact,
                    ..Member::default()
                };
                let repositories = rows("repositories").map(|r| {
                    let folders: Vec<String> = (r["projects"].as_array().into_iter().flatten())
                        .filter_map(|h| rows("projects").find(|p| p["hash"] == *h))
                        .map(|p| match gone(p) {
                            true => format!("{} (gone)", shown(p)),
                            false => shown(p),
                        })
                        .collect();
                    let meta = format!(
                        "{}: {}",
                        plural(folders.len() as u64, "folder", "folders"),
                        folders.join(", ")
                    );
                    member(clean(s(&r["label"])), meta)
                });
                let alone = |p: &&Value| {
                    !rows("repositories").any(|r| {
                        (r["projects"].as_array()).is_some_and(|on| on.contains(&p["hash"]))
                    })
                };
                let projects = rows("projects").filter(alone).map(|p| {
                    let meta = match gone(p) {
                        true => "its folder is gone".into(),
                        false => plural(n(&p["nodes"]), "thing", "things"),
                    };
                    member(shown(p), meta)
                });
                let lists: [(&str, Vec<Member>); 2] = [
                    ("repositories", repositories.collect()),
                    ("projects", projects.collect()),
                ];
                let mut groups: Vec<Group> = (lists.into_iter())
                    .filter(|(_, members)| !members.is_empty())
                    .map(|(verb, members)| Group {
                        verb: verb.into(),
                        total: members.len() as u64,
                        members,
                        more: None,
                        after: Vec::new(),
                    })
                    .collect();
                if let Some(last) = groups.last_mut() {
                    last.after = links;
                }
                let page = Page {
                    key: None,
                    id: None,
                    name: "me".into(),
                    kind: "you".into(),
                    mark: Mark::Fact,
                    place: "your projects on this machine".into(),
                    record: None,
                    text: String::new(),
                    groups,
                };
                self.stack.truncate(1);
                self.stack.push(Stop {
                    page,
                    sel: 0,
                    verb: String::new(),
                });
            }
        }
    }

    /// The engine's sentence for what it would not show, under what is on screen.
    fn refuse(&mut self, title: &str, text: &str) {
        self.note = None;
        let label = if title == words::PUBLISH {
            "publish"
        } else {
            "share"
        };
        self.refused = Some((label, text.to_owned()));
    }

    /// The op the map sends without a key: a reject whose undo ran out, a follow-up of a reply,
    /// the glimpse of the selection.
    pub(crate) fn due(&mut self, now: Instant) -> Option<Op> {
        if self
            .undo
            .as_ref()
            .is_some_and(|u| now.duration_since(u.at) >= UNDO)
        {
            return self.commit_reject();
        }
        if let Some((name, args, want)) = self.outbox.pop_front() {
            return self.send_to(name, args, want);
        }
        // TD7: the store changed; once nothing is in flight, the page on screen is read again
        // (the first page from the bare reply). shortcut: the pages behind it in the trail keep
        // what they showed until opened again.
        if self.stale && self.wants.is_empty() && self.mode == Mode::Walk {
            self.stale = false;
            self.cache.clear();
            if let Some(key) = self.here().page.key.clone() {
                if key == CONV {
                    return self.send("chats --json".into(), Want::Chats { verb: None });
                }
                return self.send(format!("open {key}"), Want::Reload);
            }
            if self.stack.len() == 1 {
                return self.send(String::new(), Want::Overview);
            }
            return None;
        }
        // TT1: a note or a turn is on screen: may it be shared?
        let shares = matches!(self.mode, Mode::Turn(_)) || self.note_target().is_some();
        if self.share.is_none() && self.wants.is_empty() && shares {
            return self.send_to("team", "status".into(), Want::Sharing);
        }
        if !self.wide || !self.wants.is_empty() || self.mode != Mode::Walk {
            return None;
        }
        let key = self.selected()?.to.clone()?;
        if key.starts_with('@') || self.cache.contains_key(&key) {
            return None;
        }
        self.send(format!("open {key}"), Want::Glimpse { key })
    }

    /// CH6: a file's or a commit's page asks which chats made it (`made in`, §4.3).
    fn ask_made(&mut self, page: &Page) {
        if let Some(key) = page.key.as_deref()
            && (key.starts_with("file:") || key.starts_with("commit:"))
        {
            self.outbox.push_back((
                "knowledge",
                format!("made {key}"),
                Want::Made {
                    key: key.to_owned(),
                },
            ));
        }
    }

    /// CH6: the turn `o` reads and `n` notes: the selected turn, or the turn a selected chat
    /// row or `made in` row names; with its number, its chat's title and the chat's turn count.
    fn turn_target(&self) -> Option<(String, u64, String, Option<u64>)> {
        let stop = self.here();
        let m = stop.page.member(stop.sel)?;
        let key = (m.turn.clone()).or_else(|| m.key.clone().filter(|k| k.starts_with("turn:")))?;
        let (_, n) = chats::turn_key(&key)?;
        let on_chat = stop.page.kind == words::CHAT && m.turn.is_none();
        let chat = if on_chat {
            stop.page.name.clone()
        } else {
            m.name.clone()
        };
        let of = on_chat
            .then(|| stop.page.groups.iter().find(|g| g.verb == "turns"))
            .flatten()
            .map(|g| g.total);
        Some((key, n, chat, of))
    }

    /// CH6: the chat `f` forgets: the selected row of the Conversations page, else the chat
    /// whose page this is.
    fn forget_target(&self) -> Option<String> {
        let stop = self.here();
        let key = if stop.page.key.as_deref() == Some(CONV) {
            stop.page.member(stop.sel)?.key.clone()?
        } else {
            stop.page.key.clone()?
        };
        key.strip_prefix("ses:").map(str::to_owned)
    }

    /// FI2: the note `i` opens an issue from: the selected row, else the note whose page this is.
    fn note_target(&self) -> Option<String> {
        let id = |key: &str| key.strip_prefix("mem:note/").map(str::to_owned);
        (self.selected().and_then(|m| id(m.key.as_deref()?)))
            .or_else(|| id(self.here().page.key.as_deref()?))
    }

    /// TT1: the chat `p` publishes: the one whose page this is, when its record waits for that.
    fn publishes(&self) -> Option<String> {
        self.here().page.record.as_ref()?.publish.clone()
    }

    /// CH6: the keys of a turn read in full, the note's box and an ask. `None`: not one.
    fn chat_key(&mut self, key: &KeyEvent, now: Instant) -> Option<Option<Op>> {
        let plain = key.modifiers.difference(KeyModifiers::SHIFT).is_empty();
        match &mut self.mode {
            Mode::Turn(t) => {
                match key.code {
                    KeyCode::Esc if t.from.is_some() => t.from = None,
                    KeyCode::Esc | KeyCode::Left | KeyCode::Backspace | KeyCode::Char('o') => {
                        self.mode = Mode::Walk;
                    }
                    KeyCode::Up => t.step(false),
                    KeyCode::Down => t.step(true),
                    KeyCode::PageUp => t.page(false),
                    KeyCode::PageDown => t.page(true),
                    KeyCode::Char('v') if plain => t.select(),
                    KeyCode::Char('s') if plain => match (t.chosen(), t.chosen_text()) {
                        (Some(at), Some(lines)) => {
                            let args = format!(
                                "share turn {} --from {} --to {}",
                                t.turn,
                                at.start + 1,
                                at.end
                            );
                            let lines = Some((at.start, lines));
                            return Some(self.ask_view(words::SHARE, args.clone(), args, lines));
                        }
                        _ => self.note = Some(words::CHOOSE_FIRST.into()),
                    },
                    KeyCode::Char('[') if t.turn > 1 => {
                        let (at, of) = (format!("turn:{}/{}", t.session, t.turn - 1), t.of);
                        return Some(self.send(format!("show {at}"), Want::Turn { of }));
                    }
                    KeyCode::Char(']') if t.of.is_none_or(|of| t.turn < of) => {
                        let (at, of) = (format!("turn:{}/{}", t.session, t.turn + 1), t.of);
                        return Some(self.send(format!("show {at}"), Want::Turn { of }));
                    }
                    KeyCode::Char('n') if plain => {
                        // TT1: the selected lines are the note's text, on one line as a paste is.
                        let chosen = t.chosen_text().unwrap_or_default();
                        let words = chosen.iter().map(|l| l.trim()).filter(|l| !l.is_empty());
                        let form = NoteForm {
                            turn: t.key(),
                            n: t.turn,
                            chat: t.title.clone(),
                            text: words.collect::<Vec<_>>().join(" "),
                            lines: chosen.len(),
                        };
                        let back = std::mem::replace(&mut self.mode, Mode::Note(form));
                        self.behind = Some(Box::new(back));
                    }
                    _ => {}
                }
                Some(None)
            }
            Mode::Note(f) => {
                match key.code {
                    KeyCode::Esc => {
                        self.mode = self.behind.take().map_or(Mode::Walk, |m| *m);
                    }
                    KeyCode::Backspace => {
                        f.text.pop();
                    }
                    KeyCode::Char(c) if plain => f.text.push(c),
                    KeyCode::Enter => match f.args() {
                        Some(args) => return Some(self.send_to("note", args, Want::Saved)),
                        None => self.note = Some(words::too_long(f.text.trim().chars().count())),
                    },
                    _ => {}
                }
                Some(None)
            }
            Mode::Ask(a) => {
                let last_key = a.last_key.replace(now);
                match key.code {
                    KeyCode::Esc | KeyCode::Backspace => {
                        self.mode = self.behind.take().map_or(Mode::Walk, |m| *m);
                    }
                    KeyCode::Up => a.top = a.top.saturating_sub(1),
                    KeyCode::Down => a.top += 1,
                    KeyCode::PageUp => a.top = a.top.saturating_sub(10),
                    KeyCode::PageDown => a.top += 10,
                    KeyCode::Char(_) | KeyCode::Enter if plain => {
                        let c = key.code.as_char().unwrap_or(chats::ENTER);
                        // T61-004: after the ask was drawn and a pause since the last key.
                        let settle = |t: Option<Instant>| {
                            t.is_some_and(|t| now.saturating_duration_since(t) >= ASK_SETTLE)
                        };
                        let waited = !a.slow
                            || (settle(a.drawn) && last_key.is_none_or(|k| settle(Some(k))));
                        if !waited || (c == chats::ENTER && !a.seen) {
                            return Some(None);
                        }
                        if let Some(confirm) = a.confirms.iter().find(|x| x.key == c).cloned() {
                            if confirm.key == chats::ENTER {
                                // The form stays, with nothing to confirm: sent once.
                                a.confirms.clear();
                                a.keys = words::sending(a.title);
                                let sent = Want::Sent(a.title, confirm.args.clone());
                                return Some(self.send_to(confirm.name, confirm.args, sent));
                            }
                            self.mode = Mode::Walk;
                            let forgot = confirm.name == "knowledge";
                            return Some(self.send_to(
                                confirm.name,
                                confirm.args,
                                Want::Done { forgot },
                            ));
                        }
                    }
                    _ => {}
                }
                Some(None)
            }
            _ => None,
        }
    }

    fn commit_reject(&mut self) -> Option<Op> {
        let u = self.undo.take()?;
        self.send(format!("reject {}", u.id), Want::Reject { name: u.name })
    }

    /// A key while the map is open. `Err(op)`: the map closes, `op` (a pending reject) still goes.
    pub(crate) fn key(&mut self, key: &KeyEvent, now: Instant) -> Result<Option<Op>, Option<Op>> {
        self.note = None;
        self.refused = None;
        if let Some(op) = self.chat_key(key, now) {
            return Ok(op);
        }
        let plain = key.modifiers.difference(KeyModifiers::SHIFT).is_empty();
        match &mut self.mode {
            Mode::Find(text) | Mode::PathTo { text, .. } => {
                match key.code {
                    KeyCode::Esc => self.mode = Mode::Walk,
                    KeyCode::Backspace => {
                        text.pop();
                    }
                    KeyCode::Char(c) if plain => text.push(c),
                    KeyCode::Enter if !text.trim().is_empty() => {
                        let text = text.trim().to_owned();
                        let mode = std::mem::replace(&mut self.mode, Mode::Walk);
                        return Ok(match mode {
                            Mode::PathTo { from, .. } => {
                                self.send(format!("path {from} -> {text}"), Want::Path)
                            }
                            _ => self.send(format!("open {text}"), Want::Find { text }),
                        });
                    }
                    _ => {}
                }
                return Ok(None);
            }
            Mode::Path(p) => {
                match key.code {
                    KeyCode::Esc | KeyCode::Left | KeyCode::Backspace => self.mode = Mode::Walk,
                    KeyCode::Up => p.sel = p.sel.saturating_sub(1),
                    KeyCode::Down => p.sel = (p.sel + 1).min(p.steps.len().saturating_sub(1)),
                    KeyCode::Enter | KeyCode::Right => {
                        if let Some(to) = p.steps.get(p.sel).and_then(|m| m.to.clone()) {
                            self.mode = Mode::Walk;
                            return Ok(self.go(&to, String::new()));
                        }
                    }
                    KeyCode::Char('x') if plain => {
                        let at = At::Step(p.sel);
                        return Ok(self.reject(at, now));
                    }
                    KeyCode::Char('u') if plain => self.undo_reject(),
                    _ => {}
                }
                return Ok(None);
            }
            Mode::Lines(l) => {
                match key.code {
                    KeyCode::Esc | KeyCode::Left | KeyCode::Backspace | KeyCode::Char('o') => {
                        self.mode = Mode::Walk;
                    }
                    KeyCode::Up => l.top = l.top.saturating_sub(1),
                    KeyCode::Down => l.top = (l.top + 1).min(l.lines.len().saturating_sub(1)),
                    KeyCode::PageUp => l.top = l.top.saturating_sub(10),
                    KeyCode::PageDown => l.top = (l.top + 10).min(l.lines.len().saturating_sub(1)),
                    _ => {}
                }
                return Ok(None);
            }
            Mode::Keys => {
                self.mode = Mode::Walk;
                return Ok(None);
            }
            Mode::Walk | Mode::Turn(_) | Mode::Note(_) | Mode::Ask(_) => {}
        }
        let items = self.here().page.items().len();
        match key.code {
            KeyCode::Esc => return Err(self.commit_reject()),
            KeyCode::Up => {
                let stop = self.here_mut();
                stop.sel = stop.sel.saturating_sub(1);
            }
            KeyCode::Down => {
                let stop = self.here_mut();
                stop.sel = (stop.sel + 1).min(items.saturating_sub(1));
            }
            KeyCode::Right | KeyCode::Enter => {
                let stop = self.here();
                let verb = |g: usize| stop.page.groups[g].verb.clone();
                match stop.page.items().get(stop.sel).copied() {
                    Some(Item::Member(g, m)) => {
                        if let Some(to) = stop.page.groups[g].members[m].to.clone() {
                            let verb = verb(g);
                            return Ok(self.go(&to, verb));
                        }
                    }
                    Some(Item::More(g)) => {
                        if let Some(args) = stop.page.groups[g].more.clone() {
                            let verb = verb(g);
                            return Ok(self.send(args, Want::More { verb }));
                        }
                    }
                    None => {}
                }
            }
            KeyCode::Left | KeyCode::Backspace => {
                if self.stack.len() > 1 {
                    self.stack.pop();
                }
            }
            KeyCode::Char('p') if plain && self.publishes().is_some() => {
                if let Some(chat) = self.publishes() {
                    let args = format!("publish {chat}");
                    return Ok(self.ask_view(words::PUBLISH, format!("{args} --view"), args, None));
                }
            }
            KeyCode::Char('p') if plain => {
                let from = (self
                    .here()
                    .page
                    .key
                    .clone()
                    .map(|k| (k, self.here().page.name.clone())))
                .or_else(|| {
                    self.selected()
                        .and_then(|m| Some((m.key.clone()?, m.name.clone())))
                });
                match from {
                    Some((from, name)) => {
                        self.mode = Mode::PathTo {
                            from,
                            name,
                            text: String::new(),
                        }
                    }
                    None => {
                        self.note = Some("p asks the path from a thing: choose one first".into())
                    }
                }
            }
            KeyCode::Char('o') if plain && self.turn_target().is_some() => {
                if let Some((at, _, _, of)) = self.turn_target() {
                    return Ok(self.send(format!("show {at}"), Want::Turn { of }));
                }
            }
            KeyCode::Char('n') if plain && self.turn_target().is_some() => {
                let Some((turn, n, chat, _)) = self.turn_target() else {
                    return Ok(None);
                };
                self.behind = None;
                self.mode = Mode::Note(NoteForm {
                    turn,
                    n,
                    chat,
                    text: String::new(),
                    lines: 0,
                });
            }
            KeyCode::Char('k')
                if plain
                    && self.here().page.kind == words::CHAT
                    && self.selected().is_some_and(|m| m.mark == Mark::Model) =>
            {
                if let Some(key) = self.selected().and_then(|m| m.key.clone()) {
                    return Ok(self.send_to("note", format!("keep {key}"), Want::Keep));
                }
            }
            KeyCode::Char('i') if plain && self.note_target().is_some() => {
                // Two views, or a view behind the attempt, could open the issue twice.
                if self.issue_waits() {
                    self.note = Some(words::ISSUE_WAITS.into());
                } else if let Some(note) = self.note_target() {
                    self.note = Some(words::ISSUE_ASKS.into());
                    return Ok(self.send_to("note", format!("show {note}"), Want::Linked { note }));
                }
            }
            KeyCode::Char('s') if plain && self.note_target().is_some() => {
                if let Some(note) = self.note_target() {
                    let args = format!("share note {note}");
                    return Ok(self.ask_view(words::SHARE, args.clone(), args, None));
                }
            }
            KeyCode::Char('f') if plain && self.forget_target().is_some() => {
                if let Some(id) = self.forget_target() {
                    return Ok(self.send(format!("forget {id}"), Want::Forget));
                }
            }
            KeyCode::Char('o') if plain => {
                let key = (self.selected().and_then(|m| m.key.clone()))
                    .or_else(|| self.here().page.key.clone());
                if let Some(key) = key {
                    return Ok(self.send(format!("show {key}"), Want::Show { at: key }));
                }
            }
            KeyCode::Char('x') if plain => {
                let stop = self.here();
                let at = match stop.page.items().get(stop.sel) {
                    Some(Item::Member(g, m)) => At::Member(*g, *m),
                    _ => At::Nothing,
                };
                return Ok(self.reject(at, now));
            }
            KeyCode::Char('u') if plain && self.undo.is_some() => self.undo_reject(),
            KeyCode::Char('s') if plain => return Ok(self.next_scope()),
            KeyCode::Char('?') if plain => self.mode = Mode::Keys,
            KeyCode::Char('/') if plain => self.mode = Mode::Find(String::new()),
            KeyCode::Char(c) if plain && !c.is_whitespace() => {
                self.mode = Mode::Find(c.to_string())
            }
            _ => {}
        }
        Ok(None)
    }

    fn at_mut(&mut self, at: At) -> Option<&mut Member> {
        match at {
            At::Member(g, m) => self
                .stack
                .last_mut()?
                .page
                .groups
                .get_mut(g)?
                .members
                .get_mut(m),
            At::Step(i) => match &mut self.mode {
                Mode::Path(p) => p.steps.get_mut(i),
                _ => None,
            },
            At::Nothing => None,
        }
    }

    /// `x`: what the model proposed is marked rejected now and rejected in the store after
    /// [`UNDO`], unless `u` takes it back first. A second `x` sends the first at once.
    fn reject(&mut self, at: At, now: Instant) -> Option<Op> {
        let Some(m) = self
            .at_mut(at)
            .filter(|m| m.mark == Mark::Model && !m.rejected)
        else {
            self.note = Some("x rejects only what the model proposed (~)".into());
            return None;
        };
        let id = m.id?;
        m.rejected = true;
        let name = m.name.clone();
        let earlier = self.commit_reject();
        self.undo = Some(Undo { id, name, at: now });
        earlier
    }

    fn undo_reject(&mut self) {
        let Some(u) = self.undo.take() else { return };
        let mut unmark = |m: &mut Member| {
            if m.id == Some(u.id) {
                m.rejected = false;
            }
        };
        for stop in &mut self.stack {
            stop.page
                .groups
                .iter_mut()
                .flat_map(|g| g.members.iter_mut())
                .for_each(&mut unmark);
        }
        if let Mode::Path(p) = &mut self.mode {
            p.steps.iter_mut().for_each(unmark);
        }
        self.note = Some(format!("{} stays", u.name));
    }

    fn next_scope(&mut self) -> Option<Op> {
        self.scope = match self.scope {
            Scope::Project => Scope::Me,
            Scope::Me => Scope::Team,
            Scope::Team => Scope::Project,
        };
        self.stack.truncate(1);
        self.mode = Mode::Walk;
        match self.scope {
            Scope::Me => self.send("me".into(), Want::Me),
            Scope::Team => {
                self.stack.push(Stop {
                    page: Page {
                        key: None,
                        id: None,
                        name: "team".into(),
                        kind: "team".into(),
                        mark: Mark::Fact,
                        place: "the team's shared map is not read here yet; /team shows the team"
                            .into(),
                        record: None,
                        text: String::new(),
                        groups: Vec::new(),
                    },
                    sel: 0,
                    verb: String::new(),
                });
                None
            }
            Scope::Project => None,
        }
    }

    /// `c`: the reference the composer gets: `@path` for a thing in a file, else its key.
    pub(crate) fn reference(&self) -> Option<String> {
        let m = self.selected()?;
        match (&m.path, &m.key) {
            (Some(p), _) => Some(format!("@{p} ")),
            (None, Some(k)) => Some(format!("`{}` ", clean(k))),
            _ => None,
        }
    }

    /// Pasted text goes into what is being typed, on one line.
    pub(crate) fn paste(&mut self, text: &str) {
        if let Mode::Note(f) = &mut self.mode {
            f.text.push_str(&text.replace(['\n', '\r'], " "));
        }
        if let Mode::Find(t) | Mode::PathTo { text: t, .. } = &mut self.mode {
            t.push_str(&text.replace(['\n', '\r'], " "));
        }
    }

    // ---- drawing ------------------------------------------------------------------------

    /// T61-004: the ask on screen is being drawn now (its first draw starts its wait).
    pub(crate) fn drawn(&mut self, now: Instant) {
        if let Mode::Ask(a) = &mut self.mode {
            a.drawn.get_or_insert(now);
        }
    }

    /// The whole place, exactly `h` lines.
    pub(crate) fn lines(&mut self, w: u16, h: u16, status: L) -> Vec<L> {
        let g = Grid::wide(w);
        self.wide = g.w >= GLIMPSE;
        let dot = theme::glyph(theme::SEP);
        // TT1: a refusal stands under the body, which gives it the room.
        let mut foot = match &self.refused {
            Some((label, text)) => chats::refusal(g, label, text),
            None => Vec::new(),
        };
        foot.truncate(usize::from(h).saturating_sub(5) / 2);
        if !foot.is_empty() {
            foot.insert(0, Line::default());
        }
        let room = usize::from(h).saturating_sub(5 + foot.len());
        if let Mode::Ask(a) = &mut self.mode {
            let rows = a.body(g).len();
            // `window` keeps a row for its own line when not all fit
            a.seen |= rows <= room || a.top + room.saturating_sub(1).max(1) >= rows;
        }
        let turn = match &mut self.mode {
            Mode::Turn(t) => Some(t.body(g, room)),
            _ => None,
        };
        let (title_row, mut body, keys) = match &self.mode {
            Mode::Path(p) => {
                let sep = theme::glyph(theme::TRAIL);
                let title = chrome::title(
                    g,
                    &cut(&format!("path {sep} {} {sep} {}", p.from, p.to), g.inner()),
                    vec![],
                );
                let keys = format!(
                    "{} a step {dot} enter opens it {dot} esc map",
                    theme::glyph(ARROWS)
                );
                (
                    title,
                    path_lines(g, p, self.undo.is_some()),
                    self.key_row(g, &keys, "", false),
                )
            }
            Mode::Lines(l) => {
                let sep = theme::glyph(theme::TRAIL);
                let title = chrome::title(
                    g,
                    &cut(&format!("lines {sep} {}", clean(&l.at)), g.inner()),
                    vec![],
                );
                let mut body = Vec::new();
                for (num, text) in l.lines.iter().skip(l.top) {
                    body.extend(chrome::quoted(g, None, &num.to_string(), text, true));
                }
                if l.lines.is_empty() {
                    body.push(Line::from(vec![
                        pad(MARGIN),
                        styled("no lines to show", Role::Quiet),
                    ]));
                }
                let keys = format!(
                    "{} scroll {dot} read only {dot} esc back",
                    theme::glyph(ARROWS)
                );
                (title, body, self.key_row(g, &keys, "", true))
            }
            Mode::Turn(t) => {
                let (body, lit) = turn.unwrap_or_default();
                let hints = t.keys(g, self.share.is_some_and(|(_, lines)| lines));
                (t.title_row(g), body, self.key_row(g, &hints, "", !lit))
            }
            Mode::Note(f) => {
                let keys = self.key_row(g, words::KEYS_NOTE, "", false);
                (f.title_row(g), f.body(g), keys)
            }
            Mode::Ask(a) => {
                let body = chats::window(a.body(g), a.top, room);
                let keys = self.key_row(g, a.keys(), "", true);
                (a.title_row(g), body, keys)
            }
            Mode::Keys => {
                let title = chrome::title(
                    g,
                    "Keys of the map",
                    vec![styled("any key closes", Role::Quiet)],
                );
                let rows: [(&str, &str); 15] = [
                    (theme::glyph(ARROWS), "a member; headings are skipped"),
                    ("→ enter", "open it"),
                    ("← bksp", "back to exactly where you were"),
                    ("/ or type", "find a thing by name"),
                    ("p", "the path to another thing; a chat: publish"),
                    ("o", "the lines it comes from; on a turn, the turn"),
                    ("n i s", "a note on a turn; a note: issue, share it"),
                    ("k", "keep what the model suggested as a note"),
                    ("f", "forget a chat; it asks first"),
                    ("x", "reject what the model proposed"),
                    ("u", "undo a reject, for a few seconds"),
                    ("c", "a reference to it in the composer"),
                    ("s", "project, me, team"),
                    ("enter", "on \"N more\": the whole group"),
                    ("esc", "the chat"),
                ];
                let body = rows
                    .iter()
                    .map(|(k, what)| {
                        let k = if theme::look().ascii {
                            k.replace('→', ">").replace('←', "<")
                        } else {
                            (*k).to_owned()
                        };
                        Line::from(vec![
                            pad(MARGIN),
                            styled(pad_to(&k, 12), Role::Strong),
                            styled(cut(what, g.inner().saturating_sub(12)), Role::Ink),
                        ])
                    })
                    .collect();
                (title, body, self.key_row(g, "", "esc map", true))
            }
            Mode::Walk | Mode::Find(_) | Mode::PathTo { .. } => {
                let lit = self.mode == Mode::Walk;
                let body = self.walk_body(g, room, lit);
                let long = format!(
                    "find a thing by name {dot} {} open {dot} {} back {dot} p path {dot} ? keys",
                    theme::glyph(RIGHT),
                    theme::glyph(LEFT)
                );
                // TD7: the short row where the long one would be cut (`?` lists every key)
                let hints = if g.narrow || long.width() + "esc chat".len() + 3 > g.inner() {
                    format!("find {dot} ? keys")
                } else {
                    long
                };
                // CH6: a chat's page and the Conversations page say their own keys
                let page = &self.here().page;
                let chatty = page.key.as_deref() == Some(CONV) || page.kind == words::CHAT;
                let hints = match (page.key.as_deref() == Some(CONV), page.kind == words::CHAT) {
                    _ if self.note_target().is_some() => {
                        match (self.share.is_some_and(|(notes, _)| notes), g.narrow) {
                            (true, true) => words::KEYS_OF_NOTE_SHARE_NARROW,
                            (true, false) => words::KEYS_OF_NOTE_SHARE,
                            (false, true) => words::KEYS_OF_NOTE_NARROW,
                            (false, false) => words::KEYS_OF_NOTE,
                        }
                        .to_owned()
                    }
                    (true, _) if g.narrow => words::KEYS_LIST_NARROW.to_owned(),
                    (true, _) => words::KEYS_LIST.to_owned(),
                    (_, true) if g.narrow => words::KEYS_CHAT_NARROW.to_owned(),
                    (_, true) => words::KEYS_CHAT.to_owned(),
                    _ => hints,
                };
                let keys = match &self.mode {
                    Mode::Find(t) => self.input_row(g, "find", t, "enter opens"),
                    Mode::PathTo { name, text, .. } => {
                        self.input_row(g, &format!("path from {name} to"), text, "enter asks")
                    }
                    _ => {
                        let empty = self.here().page.items().is_empty();
                        let right = if g.narrow || chatty { "" } else { "esc chat" };
                        self.key_row(g, &hints, right, empty)
                    }
                };
                (self.trail(g), body, keys)
            }
        };
        body.extend(foot);
        place(usize::from(h), title_row, body, vec![keys], status)
    }

    /// The key row: what the keys do here, or once the note, or the reject's undo.
    /// `lit`: nothing else on screen takes Enter (the lines, the keys, an empty page), so the
    /// lit cell stands here.
    fn key_row(&self, g: Grid, hints: &str, right: &str, lit: bool) -> L {
        let (text, role) = match (&self.undo, &self.note) {
            (Some(u), _) => (
                format!("rejected {} {} u undoes", u.name, theme::glyph(theme::SEP)),
                Role::Attn,
            ),
            (None, Some(note)) => (note.clone(), Role::Ink),
            (None, None) => (chats::glyphs(hints), Role::Quiet),
        };
        let right = if right.is_empty() {
            vec![]
        } else {
            vec![styled(right, Role::Quiet)]
        };
        let room = g.inner().saturating_sub(if right.is_empty() {
            0
        } else {
            width(&right) + 3
        });
        let mut left = lead(lit);
        left.push(styled(cut(&text, room), role));
        lr(left, right, g.w)
    }

    /// The row being typed into, with the lit cell (Enter acts there now).
    fn input_row(&self, g: Grid, label: &str, text: &str, right: &str) -> L {
        let mut spans = lead(true);
        spans.push(styled(format!("{label} "), Role::Quiet));
        let room = g.inner().saturating_sub(label.width() + 1);
        // the end of what is typed stays in view
        let shown: String = {
            let chars: Vec<char> = text.chars().collect();
            let mut start = 0;
            while chars[start..].iter().collect::<String>().width() > room && start < chars.len() {
                start += 1;
            }
            chars[start..].iter().collect()
        };
        spans.push(styled(shown, Role::Ink));
        let right = if g.narrow {
            vec![]
        } else {
            vec![styled(right, Role::Quiet)]
        };
        lr(spans, right, g.w)
    }

    /// The trail (§4.18): the way here as a sentence that ends where the page begins, dropping
    /// from the left when narrow; the scope at the right.
    fn trail(&self, g: Grid) -> L {
        let sep = format!(" {}", theme::glyph(theme::TRAIL));
        let mut toks: Vec<(String, Role)> = Vec::new();
        for (i, stop) in self
            .stack
            .iter()
            .enumerate()
            .take(self.stack.len().saturating_sub(1))
        {
            toks.push((format!("{}{sep} ", stop.page.name), Role::Ink));
            let verb = &self.stack[i + 1].verb;
            if !matches!(verb.as_str(), "holds" | "") {
                toks.push((format!("{verb}{sep} "), Role::Quiet));
            }
        }
        let right: Vec<Span<'static>> = if g.narrow {
            vec![]
        } else {
            let d = theme::glyph(theme::SEP);
            let word = |w: &str, on: bool| styled(w, if on { Role::Strong } else { Role::Quiet });
            vec![
                word("project", self.scope == Scope::Project),
                styled(format!(" {d} "), Role::Quiet),
                word("me", self.scope == Scope::Me),
                styled(format!(" {d} "), Role::Quiet),
                word("team", self.scope == Scope::Team),
            ]
        };
        let room = g.inner().saturating_sub(width(&right) + 1);
        let ell = format!("{}{sep} ", theme::glyph(theme::ELLIPSIS));
        let mut cutoff = false;
        let used = |t: &[(String, Role)], c: bool| {
            t.iter().map(|x| x.0.width()).sum::<usize>() + if c { ell.width() } else { 0 }
        };
        while !toks.is_empty() && used(&toks, cutoff) > room {
            toks.remove(0);
            cutoff = true;
        }
        let mut spans = vec![pad(MARGIN)];
        if cutoff && room >= ell.width() {
            spans.push(styled(ell, Role::Quiet));
        }
        for (t, r) in toks {
            spans.push(styled(t.trim_end().to_owned() + " ", r));
        }
        // the last separator ends the line: no trailing blank
        if let Some(last) = spans.last_mut() {
            *last = Span::styled(last.content.trim_end().to_owned(), last.style);
        }
        lr(spans, right, g.w)
    }

    /// This page (and, when wide, the glimpse), windowed to `room` rows around the selection.
    fn walk_body(&self, g: Grid, room: usize, lit: bool) -> Vec<L> {
        let stop = self.here();
        // CH6: a chat's rows are long and say what Enter opens; no glimpse beside them (the mock's)
        let chatty = stop.page.key.as_deref() == Some(CONV) || stop.page.kind == words::CHAT;
        if g.w < GLIMPSE || chatty {
            let (lines, sel) = page_lines(g, &stop.page, lit.then_some(stop.sel));
            return window(lines, sel, room);
        }
        let lw = g.w * 11 / 20;
        // both columns keep the wide layout (the mock's), though each is under 60 columns
        let lg = Grid { w: lw, ..g };
        let (lines, sel) = page_lines(lg, &stop.page, lit.then_some(stop.sel));
        let left = window(lines, sel, room);
        let rg = Grid { w: g.w - lw, ..g };
        let right = self.glimpse(rg);
        (0..left.len().max(right.len()).min(room))
            .map(|i| {
                let mut spans = left.get(i).cloned().unwrap_or_default().spans;
                let used = width(&spans);
                let r = right.get(i).cloned().unwrap_or_default().spans;
                if used <= lw && width(&r) <= g.w - lw {
                    spans.push(pad(lw - used));
                    spans.extend(r);
                }
                Line::from(spans)
            })
            .collect()
    }

    /// Where Enter leads (§4.18, the yazi lesson): the selected member's own page, or, for one
    /// that leads nowhere, what it is and where it came from.
    fn glimpse(&self, g: Grid) -> Vec<L> {
        let stop = self.here();
        let Some(m) = stop.page.member(stop.sel) else {
            return Vec::new();
        };
        let page = match m.to.as_deref() {
            Some(to @ (CODE | DOCS)) => Some(self.concept_page(to)),
            Some(to) => self.cache.get(to).cloned(),
            None => None,
        };
        if let Some(page) = page {
            return page_lines(g, &page, None).0;
        }
        let mut out = vec![Line::from(vec![
            pad(MARGIN),
            mark_span(m.mark),
            pad(1),
            styled(
                cut(&m.name, g.inner().saturating_sub(2)),
                name_role(m.mark, true),
            ),
        ])];
        if m.to.is_some() {
            // asked of the engine; drawn when it answers
            return out;
        }
        for l in wrap(&m.meta, g.inner().saturating_sub(2)) {
            out.push(Line::from(vec![pad(MARGIN + 2), styled(l, Role::Quiet)]));
        }
        out.push(Line::default());
        let why = match m.mark {
            Mark::Model => "proposed by the model; x rejects it, o opens the lines it cites",
            Mark::Person => "said by a person on the team; o opens where",
            Mark::Fact => "read from the files, git or the session record; o opens it",
        };
        for l in wrap(why, g.inner().saturating_sub(2)) {
            out.push(Line::from(vec![pad(MARGIN + 2), styled(l, Role::Quiet)]));
        }
        out
    }
}

fn mark_span(m: Mark) -> Span<'static> {
    match m {
        Mark::Fact => pad(1),
        Mark::Person => styled(theme::glyph(theme::PERSON), Role::Ink),
        Mark::Model => styled(theme::glyph(theme::MODEL), Role::Model),
    }
}

fn name_role(m: Mark, sel: bool) -> Role {
    match (sel, m) {
        (_, Mark::Model) => Role::Model,
        (true, _) => Role::Strong,
        _ => Role::Ink,
    }
}

/// One page: its name, kind and where it comes from, its own text behind the gutter, then its
/// groups, each member on a line with its origin mark. Returns the lines and the selection's line.
fn page_lines(g: Grid, page: &Page, sel: Option<usize>) -> (Vec<L>, usize) {
    let dot = theme::glyph(theme::SEP);
    let head_role = if page.mark == Mark::Model {
        Role::Model
    } else {
        Role::Strong
    };
    let mut out = vec![lr(
        vec![
            pad(MARGIN),
            mark_span(page.mark),
            pad(1),
            styled(cut(&page.name, g.inner().saturating_sub(2)), head_role),
        ],
        vec![styled(page.kind.clone(), Role::Quiet)],
        g.w,
    )];
    for l in wrap(&chats::glyphs(&page.place), g.inner().saturating_sub(2)) {
        if !l.is_empty() {
            out.push(Line::from(vec![pad(MARGIN + 2), styled(l, Role::Quiet)]));
        }
    }
    if let Some(r) = &page.record {
        let right = match r.publish {
            Some(_) => vec![styled(words::P_PUBLISH, Role::Strong)],
            None => vec![],
        };
        let word = vec![styled(r.word.clone(), Role::Ink)];
        out.extend(chrome::row(g, None, "record", word, right));
    }
    if !page.text.is_empty() && page.text != page.name {
        // model or project text: behind the gutter, a few lines at most
        let avail = g.inner().saturating_sub(4).max(1);
        let mut pieces = wrap(&page.text, avail);
        if pieces.len() > 3 {
            pieces.truncate(3);
            pieces[2] = cut(
                &format!("{} {}", pieces[2], theme::glyph(theme::ELLIPSIS)),
                avail,
            );
        }
        for p in pieces {
            out.push(Line::from(vec![
                pad(MARGIN + 2),
                styled(theme::glyph(theme::GUTTER), Role::Quiet),
                pad(1),
                styled(p, Role::Ink),
            ]));
        }
    }
    let longest = (page.groups.iter())
        .flat_map(|g| &g.members)
        .map(|m| m.name.width())
        .max()
        .unwrap_or(0);
    let name_w = (longest + 2).min(34).min(g.inner() / 2).max(4);
    let mut sel_line = 0;
    let mut i = 0;
    // CH6: the Conversations page is its list of chats, with no heading (the mock's)
    let list = page.key.as_deref() == Some(CONV);
    for grp in &page.groups {
        out.push(Line::default());
        if !list {
            out.push(Line::from(vec![
                pad(MARGIN + 2),
                styled(format!("{} {}", grp.verb, count(grp.total)), Role::Quiet),
            ]));
        }
        for m in &grp.members {
            let lit = sel == Some(i);
            if lit {
                sel_line = out.len();
            }
            if !m.under.is_empty() || !m.day.is_empty() {
                out.extend(two_line_row(g, m, lit, list));
                i += 1;
                continue;
            }
            let mut spans = lead(lit);
            spans.push(pad(2));
            spans.push(mark_span(m.mark));
            spans.push(pad(1));
            let role = if m.rejected {
                Role::Quiet
            } else {
                name_role(m.mark, lit)
            };
            if g.narrow {
                spans.push(styled(cut(&m.name, g.inner().saturating_sub(6)), role));
            } else {
                let nm = cut(&m.name, name_w - 1);
                spans.push(styled(pad_to(&nm, name_w), role));
                let meta = if m.rejected {
                    format!("rejected {dot} u undoes")
                } else {
                    m.meta.clone()
                };
                let room = g.w.saturating_sub(width(&spans) + MARGIN + 3);
                spans.push(styled(cut(&chats::glyphs(&meta), room), Role::Quiet));
            }
            let right = if m.to.is_some() && !m.rejected {
                vec![styled(theme::glyph(theme::TRAIL), Role::Quiet)]
            } else {
                vec![]
            };
            out.push(lr(spans, right, g.w));
            i += 1;
        }
        if grp.more.is_some() {
            let lit = sel == Some(i);
            if lit {
                sel_line = out.len();
            }
            let more = grp.total.saturating_sub(grp.members.len() as u64);
            let mut spans = lead(lit);
            spans.push(pad(4));
            spans.push(styled(
                cut(
                    &format!("{} more {dot} enter lists them", count(more)),
                    g.inner().saturating_sub(4),
                ),
                Role::Quiet,
            ));
            out.push(Line::from(spans));
            i += 1;
        }
        let indent = if list { MARGIN } else { MARGIN + 4 };
        for a in &grp.after {
            for l in wrap(&chats::glyphs(a), g.w.saturating_sub(indent + MARGIN)) {
                out.push(Line::from(vec![pad(indent), styled(l, Role::Quiet)]));
            }
        }
    }
    let said = page.groups.iter().any(|g| !g.after.is_empty());
    if page.groups.iter().all(|g| g.members.is_empty()) && !page.groups.is_empty() && !said {
        out.push(Line::from(vec![
            pad(MARGIN + 4),
            styled("nothing here yet", Role::Quiet),
        ]));
    }
    (out, sel_line)
}

/// CH6: a member whose meta does not fit beside it (a chat with its day, a chat that made a
/// file with the lines): the name on its line, the day or `›` ranged right, then each line under
/// it whole (wrapped, never cut: the lines are the point).
/// `list`: a row of the Conversations page, at the page's own column (no origin mark).
fn two_line_row(g: Grid, m: &Member, lit: bool, list: bool) -> Vec<L> {
    let right = if !m.day.is_empty() {
        vec![styled(m.day.clone(), Role::Quiet)]
    } else if m.to.is_some() {
        vec![styled(theme::glyph(theme::TRAIL), Role::Quiet)]
    } else {
        vec![]
    };
    let mut spans = lead(lit);
    spans.push(pad(2));
    if !list {
        spans.push(mark_span(m.mark));
        spans.push(pad(1));
    }
    let room =
        g.w.saturating_sub(width(&spans) + width(&right) + MARGIN + 2);
    spans.push(styled(cut(&m.name, room), name_role(m.mark, lit)));
    let mut out = vec![lr(spans, right, g.w)];
    let at = if list { MARGIN + 2 } else { MARGIN + 6 };
    let room = g.w.saturating_sub(at + MARGIN);
    for u in &m.under {
        // a chat's counts are cut, as its title is (the mock's); the lines a chat changed wrap whole
        let lines = if list {
            vec![cut(&chats::glyphs(u), room)]
        } else {
            wrap(&chats::glyphs(u), room)
        };
        for l in lines {
            out.push(Line::from(vec![pad(at), styled(l, Role::Quiet)]));
        }
    }
    out
}

/// The path's ladder (§4.19): each step with its origin, the verb between them, and what it
/// means that a step is the model's.
fn path_lines(g: Grid, p: &PathView, undoing: bool) -> Vec<L> {
    let mut b = Vec::new();
    for (i, m) in p.steps.iter().enumerate() {
        let lit = i == p.sel;
        let mut spans = lead(lit);
        spans.push(mark_span(m.mark));
        spans.push(pad(1));
        let role = if m.rejected {
            Role::Quiet
        } else if m.mark == Mark::Model {
            Role::Model
        } else {
            Role::Strong
        };
        if g.narrow {
            spans.push(styled(cut(&m.name, g.inner().saturating_sub(2)), role));
        } else {
            spans.push(styled(pad_to(&cut(&m.name, 25), 26), role));
            let room = g.w.saturating_sub(width(&spans) + MARGIN);
            let meta = if m.rejected {
                "rejected".to_owned()
            } else {
                m.meta.clone()
            };
            spans.push(styled(cut(&meta, room), Role::Quiet));
        }
        b.push(Line::from(spans));
        if let Some(v) = p.verbs.get(i) {
            b.push(Line::from(vec![
                pad(MARGIN + 4),
                styled(v.clone(), Role::Quiet),
            ]));
        }
    }
    b.push(Line::default());
    let hops = p.verbs.len() as u64;
    let model = p.steps.iter().filter(|m| m.mark == Mark::Model).count();
    let mut say = format!("{}.", plural(hops, "hop", "hops"));
    if model == 1 {
        say.push_str(" One of them is the model's (~): x rejects it.");
    } else if model > 1 {
        say.push_str(&format!(
            " {model} of them are the model's (~): x rejects one."
        ));
    }
    if undoing {
        say.push_str(" A rejected step leaves the map; p asks the path again.");
    }
    b.extend(
        wrap(&say, g.measure())
            .into_iter()
            .map(|l| Line::from(vec![pad(MARGIN), styled(l, Role::Quiet)])),
    );
    b
}

/// `room` rows of a page, the selection in view.
fn window(lines: Vec<L>, sel: usize, room: usize) -> Vec<L> {
    if lines.len() <= room {
        return lines;
    }
    let start = sel.saturating_sub(room * 2 / 3).min(lines.len() - room);
    lines.into_iter().skip(start).take(room).collect()
}

impl AppState {
    /// The open map as the whole screen.
    pub(crate) fn render_map(&mut self, frame: &mut Frame<'_>) {
        let area = frame.area();
        let status = self.status_line(Grid::chat(area.width));
        let now = (self.clock)();
        if let Some(map) = &mut self.map {
            map.drawn(now);
            let lines = map.lines(area.width, area.height, status);
            frame.render_widget(Paragraph::new(lines), area);
        }
    }

    /// A key while the map is open.
    pub(crate) fn map_key(&mut self, key: &KeyEvent) -> Option<Op> {
        let now = (self.clock)();
        let map = self.map.as_mut()?;
        if map.mode == Mode::Walk && key.code == KeyCode::Char('c') && key.modifiers.is_empty() {
            let reference = map.reference();
            let op = map.commit_reject();
            self.map_left_team |= map.left_team();
            self.map = None;
            if let Some(r) = reference {
                self.input.insert_str(r);
            }
            return op;
        }
        match map.key(key, now) {
            Ok(op) => op,
            Err(op) => {
                self.map_left_team |= map.left_team();
                self.map = None;
                op
            }
        }
    }

    /// What the map sends on its own (lib.rs's tick), or the open team place's view asked again
    /// after `TeamUpdated` (TD7): `None` when there is nothing.
    pub fn due_op(&mut self) -> Option<Op> {
        if std::mem::take(&mut self.team_stale)
            && let Some(name) = self.team_place.as_ref().map(|p| p.command())
        {
            return Some(Op::Command {
                name: name.into(),
                args: String::new(),
            });
        }
        let now = (self.clock)();
        if let Some(op) = self.attach_due(now) {
            return Some(op);
        }
        if let Some(op) = self.rewind_due() {
            return Some(op);
        }
        let op = self.map.as_mut()?.due(now);
        self.dirty |= op.is_some();
        op
    }
}

#[cfg(test)]
#[path = "map_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "map_chat_tests.rs"]
mod chat_tests;
