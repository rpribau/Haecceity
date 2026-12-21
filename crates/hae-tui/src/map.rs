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
use crate::chrome::{
    self, Grid, L, MARGIN, cut, lead, lr, pad, pad_to, place, styled, width, wrap,
};
use crate::theme::{self, Glyph, Role};

/// A reject is sent this long after `x`; `u` takes it back until then.
pub(crate) const UNDO: Duration = Duration::from_secs(5);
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mark {
    /// Read from the files, git or the session record: no mark.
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

#[derive(Clone, Debug, PartialEq)]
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
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Group {
    pub verb: String,
    pub total: u64,
    pub members: Vec<Member>,
    /// The `/knowledge more` arguments that list the whole group, when some are not shown.
    pub more: Option<String>,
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
    wants: VecDeque<Want>,
    outbox: VecDeque<(String, Want)>,
    cache: HashMap<String, Page>,
    undo: Option<Undo>,
    /// The last frame was wide enough for the glimpse.
    wide: bool,
    /// TD7: the store changed while the map was open; the page on screen is read again.
    pub(crate) stale: bool,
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
fn count(x: u64) -> String {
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
            }
        })
        .collect();
    Some(Page {
        id: node["id"].as_i64(),
        name: clean(s(&node["label"])),
        kind: clean(s(&node["detail"])).replace('_', " "),
        place: place_of(node, mark),
        text: clean(s(&node["text"])),
        mark,
        key,
        groups,
    })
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
        text: String::new(),
        groups: vec![Group {
            verb: verb.to_owned(),
            total: members.len() as u64,
            members,
            more: None,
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
fn ago(now: u64, then: u64) -> String {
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
            })
            .collect();
        let mut groups = vec![Group {
            verb: "holds".into(),
            total: holds.len() as u64,
            members: holds,
            more: None,
        }];
        if !meet.is_empty() {
            groups.push(Group {
                verb: "where they meet".into(),
                total: meet.len() as u64,
                members: meet,
                more: None,
            });
        }
        Page {
            key: None,
            id: None,
            name: self.project.clone(),
            kind: "project".into(),
            mark: Mark::Fact,
            place,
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
            text: String::new(),
            groups: vec![Group {
                verb: "holds".into(),
                total: members.len() as u64,
                members,
                more: None,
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
        self.wants.push_back(want);
        Some(Op::Command {
            name: "knowledge".into(),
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
            format!("open {key}"),
            Want::Open {
                verb: String::new(),
            },
        ));
    }

    /// A reply of the engine is the map's: one of its ops is in flight.
    pub(crate) fn waiting(&self) -> bool {
        !self.wants.is_empty()
    }

    /// A reply to one of the map's own ops.
    pub(crate) fn reply(&mut self, text: &str, is_error: bool, data: &Value) {
        let Some(want) = self.wants.pop_front() else {
            return;
        };
        let kind = s(&data["answer"]["kind"]);
        if is_error {
            if let Want::Glimpse { .. } = want {
                return;
            }
            self.note = Some(clean(text));
            return;
        }
        match want {
            Want::Open { verb } => match (kind, page_of(data)) {
                (_, Some(page)) => self.push(page, verb),
                ("ambiguous", _) => {
                    let name = clean(s(&data["answer"]["name"]));
                    if let Some(page) = list_page(&name, "names", data) {
                        self.push(page, String::new());
                    }
                }
                _ => self.note = Some("nothing there any more".into()),
            },
            Want::Glimpse { key } => {
                if let Some(page) = page_of(data) {
                    self.cache.insert(key, page);
                }
            }
            Want::Find { text: name } => match (kind, page_of(data)) {
                (_, Some(page)) => self.push(page, "found".into()),
                ("ambiguous", _) => {
                    if let Some(page) = list_page(&clean(&name), "names", data) {
                        self.push(page, "found".into());
                    }
                }
                // not a name: the words, ranked
                _ => self
                    .outbox
                    .push_back((format!("find {name}"), Want::FindHits { text: name })),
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
                if let Some(page) = page_of(data) {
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
            Want::Me => {
                let projects: Vec<Member> = (data["projects"].as_array().into_iter().flatten())
                    .map(|p| Member {
                        id: None,
                        to: None,
                        key: None,
                        name: clean(s(&p["name"])),
                        meta: if p["missing"].as_bool() == Some(true) {
                            "its folder is gone".into()
                        } else {
                            plural(n(&p["nodes"]), "thing", "things")
                        },
                        mark: Mark::Fact,
                        path: None,
                        rejected: false,
                    })
                    .collect();
                let page = Page {
                    key: None,
                    id: None,
                    name: "me".into(),
                    kind: "you".into(),
                    mark: Mark::Fact,
                    place: "your projects on this machine".into(),
                    text: String::new(),
                    groups: vec![Group {
                        verb: "projects".into(),
                        total: projects.len() as u64,
                        members: projects,
                        more: None,
                    }],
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
        if let Some((args, want)) = self.outbox.pop_front() {
            return self.send(args, want);
        }
        // TD7: the store changed; once nothing is in flight, the page on screen is read again
        // (the first page from the bare reply). shortcut: the pages behind it in the trail keep
        // what they showed until opened again.
        if self.stale && self.wants.is_empty() && self.mode == Mode::Walk {
            self.stale = false;
            self.cache.clear();
            if let Some(key) = self.here().page.key.clone() {
                return self.send(format!("open {key}"), Want::Reload);
            }
            if self.stack.len() == 1 {
                return self.send(String::new(), Want::Overview);
            }
            return None;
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

    fn commit_reject(&mut self) -> Option<Op> {
        let u = self.undo.take()?;
        self.send(format!("reject {}", u.id), Want::Reject { name: u.name })
    }

    /// A key while the map is open. `Err(op)`: the map closes, `op` (a pending reject) still goes.
    pub(crate) fn key(&mut self, key: &KeyEvent, now: Instant) -> Result<Option<Op>, Option<Op>> {
        self.note = None;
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
            Mode::Walk => {}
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
        if let Mode::Find(t) | Mode::PathTo { text: t, .. } = &mut self.mode {
            t.push_str(&text.replace(['\n', '\r'], " "));
        }
    }

    // ---- drawing ------------------------------------------------------------------------

    /// The whole place, exactly `h` lines.
    pub(crate) fn lines(&mut self, w: u16, h: u16, status: L) -> Vec<L> {
        let g = Grid::wide(w);
        self.wide = g.w >= GLIMPSE;
        let dot = theme::glyph(theme::SEP);
        let (title_row, body, keys) = match &self.mode {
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
            Mode::Keys => {
                let title = chrome::title(
                    g,
                    "Keys of the map",
                    vec![styled("any key closes", Role::Quiet)],
                );
                let rows: [(&str, &str); 12] = [
                    (theme::glyph(ARROWS), "a member; headings are skipped"),
                    ("→ enter", "open it"),
                    ("← bksp", "back to exactly where you were"),
                    ("/ or type", "find a thing by name"),
                    ("p", "the path from here to another thing"),
                    ("o", "the lines it comes from, read only"),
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
                let room = usize::from(h).saturating_sub(5);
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
                let keys = match &self.mode {
                    Mode::Find(t) => self.input_row(g, "find", t, "enter opens"),
                    Mode::PathTo { name, text, .. } => {
                        self.input_row(g, &format!("path from {name} to"), text, "enter asks")
                    }
                    _ => {
                        let empty = self.here().page.items().is_empty();
                        self.key_row(g, &hints, if g.narrow { "" } else { "esc chat" }, empty)
                    }
                };
                (self.trail(g), body, keys)
            }
        };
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
            (None, None) => (hints.to_owned(), Role::Quiet),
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
        if g.w < GLIMPSE {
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
    for l in wrap(&page.place, g.inner().saturating_sub(2)) {
        if !l.is_empty() {
            out.push(Line::from(vec![pad(MARGIN + 2), styled(l, Role::Quiet)]));
        }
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
    for grp in &page.groups {
        out.push(Line::default());
        out.push(Line::from(vec![
            pad(MARGIN + 2),
            styled(format!("{} {}", grp.verb, count(grp.total)), Role::Quiet),
        ]));
        for m in &grp.members {
            let lit = sel == Some(i);
            if lit {
                sel_line = out.len();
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
                spans.push(styled(cut(&meta, room), Role::Quiet));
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
    }
    if page.groups.iter().all(|g| g.members.is_empty()) && !page.groups.is_empty() {
        out.push(Line::from(vec![
            pad(MARGIN + 4),
            styled("nothing here yet", Role::Quiet),
        ]));
    }
    (out, sel_line)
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
        if let Some(map) = &mut self.map {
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
            self.map = None;
            if let Some(r) = reference {
                self.input.insert_str(r);
            }
            return op;
        }
        match map.key(key, now) {
            Ok(op) => op,
            Err(op) => {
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
        let op = self.map.as_mut()?.due(now);
        self.dirty |= op.is_some();
        op
    }
}

#[cfg(test)]
#[path = "map_tests.rs"]
mod tests;
