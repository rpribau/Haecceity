//! TD6 (docs/design/TUI-DESIGN.md §4.20, §4.21): `/team` and `/kanban` as places. They are
//! drawn from the engine's own replies (`CommandReply.data`, the `hae_team::views` shapes
//! `TeamStatus` and `Board`, read here as JSON so the TUI does not depend on `hae-team`); the
//! text reply stays for `hae run` and is what a reply without that data shows. Team names,
//! logins, card titles and directive titles are written by other people: every one passes
//! `visible`, a `┃` in them is drawn `|`, and they stand in their column after an engine mark,
//! a number or the margin of a list row, never as a line of the engine's. Notes:
//! docs/design/notes/TD6.md. TS2: with no team open, `/team` is the start place (`team/start.rs`).

mod start;

use crossterm::event::{KeyCode, KeyEvent};
use hae_protocol::Op;
use ratatui::text::Line;
use serde_json::Value;

use crate::AppState;
use crate::chrome::{self, Grid, L, MARGIN, cut, lead, lr, pad, pad_to, place, styled, title};
use crate::keymap::Action;
use crate::render::visible;
use crate::theme::{self, Role};

/// Other people's text, cleaned for a list: control characters escaped, the gutter drawn `|`.
fn clean(text: &str) -> String {
    visible(text).replace(theme::GUTTER.0, "|")
}

/// `acct:<host>/<login>` (or a bare login) → `login`.
fn login(account: &str) -> String {
    clean(account.rsplit('/').next().unwrap_or(account))
}

/// `repo:<host>/<owner>/<name>` → `owner/name`.
fn repo_name(key: &str) -> String {
    let id = key.trim_start_matches("repo:");
    let mut parts = id.splitn(2, '/');
    let (_, rest) = (parts.next(), parts.next());
    clean(rest.unwrap_or(id))
}

/// `5h`, `2d`: a card's age in its lane.
fn age(secs: u64) -> String {
    match secs {
        s if s < 3600 => format!("{}m", s / 60),
        s if s < 86_400 => format!("{}h", s / 3600),
        s => format!("{}d", s / 86_400),
    }
}

/// `just now`, `4 min ago`, `3 h ago`, `2 days ago`.
fn ago(secs: u64) -> String {
    match secs {
        s if s < 60 => "just now".into(),
        s if s < 3600 => format!("{} min ago", s / 60),
        s if s < 86_400 => format!("{} h ago", s / 3600),
        s if s < 2 * 86_400 => "1 day ago".into(),
        s => format!("{} days ago", s / 86_400),
    }
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}

#[derive(Debug, Clone, PartialEq)]
struct Person {
    account: String,
    lead: bool,
    left: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct Directive {
    title: String,
    author: String,
    from: String,
    important: bool,
}

/// `/team`'s view (`TeamStatus`): what the place draws of it.
#[derive(Debug, Clone, PartialEq)]
struct Team {
    name: String,
    role: String,
    account: Option<String>,
    repository: String,
    last_sync: Option<u64>,
    syncing: bool,
    offline: bool,
    merged: bool,
    people: Vec<Person>,
    directives: Vec<Directive>,
    pending: usize,
}

#[derive(Debug, Clone, PartialEq)]
struct Card {
    key: String,
    /// `#42`; `owner/name#42` on the board of every repository; empty for a team-only card.
    number: String,
    title: String,
    who: Vec<String>,
    since: Option<u64>,
    stalled: bool,
    /// CH6: where the card came from (a note, a teammate's chat), one sentence, cleaned.
    from: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
struct Lane {
    name: String,
    cards: Vec<Card>,
}

/// `/kanban`'s view (`Board`).
#[derive(Debug, Clone, PartialEq)]
struct Board {
    repository: Option<String>,
    cached_age: Option<u64>,
    lanes: Vec<Lane>,
}

/// The arrows of a key row (the mock's `ARROWS`; §3.4 has no row for them).
const ARROWS: theme::Glyph = theme::Glyph("↑↓", "up/down");

/// The lanes down the page (§4.21): what moves first; backlog and done fold to their heading.
const LANES: [&str; 5] = ["doing", "review", "next", "backlog", "done"];
const FOLDED: [&str; 2] = ["backlog", "done"];

#[derive(Debug, Clone, PartialEq)]
enum View {
    Team(Team),
    Kanban(Board),
    /// TS2: no team open: the start page, a plan, its result.
    Start(Box<start::Start>),
}

/// What a selectable row of the place is.
#[derive(Debug, Clone, PartialEq)]
enum Item {
    Person(String),
    Card(String),
    Fold(String),
}

/// The open `/team` or `/kanban` place.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TeamPlace {
    view: View,
    pub(crate) selected: usize,
    /// Folded lanes the person opened with Enter.
    open: Vec<String>,
    /// Unix seconds when the reply arrived: ages and "synced" are counted from it.
    now: u64,
}

impl TeamPlace {
    /// The place for a `/team` or `/kanban` reply's `data`; `None` for any other shape (a
    /// subcommand's reply, no team), which stays a notice.
    pub(crate) fn from_reply(name: &str, data: &Value, now: u64) -> Option<Self> {
        let view = match name {
            "team" => match team(data) {
                Some(t) => View::Team(t),
                None => View::Start(Box::new(start::Start::new(start::part(data)?, now))),
            },
            "kanban" => View::Kanban(board(data)?),
            _ => return None,
        };
        Some(Self {
            view,
            selected: 0,
            open: Vec::new(),
            now,
        })
    }

    /// The start place is open: the only place that draws the forge's people (T99-002).
    pub(crate) fn is_start(&self) -> bool {
        matches!(self.view, View::Start(_))
    }

    /// TD7: the same view, read again: the selection and the opened lanes stay.
    pub(crate) fn keep(&mut self, old: TeamPlace) {
        if let (View::Start(new), View::Start(was)) = (&mut self.view, old.view.clone()) {
            new.merge(*was);
        }
        self.open = old.open;
        self.selected = old.selected.min(self.items().len().saturating_sub(1));
    }

    /// The command whose reply this place draws.
    pub(crate) fn command(&self) -> &'static str {
        match self.view {
            View::Team(_) | View::Start(_) => "team",
            View::Kanban(_) => "kanban",
        }
    }

    fn items(&self) -> Vec<Item> {
        match &self.view {
            View::Team(t) => (t.people.iter())
                .map(|p| Item::Person(p.account.clone()))
                .collect(),
            View::Start(_) => Vec::new(),
            View::Kanban(b) => {
                let mut out = Vec::new();
                for lane in &b.lanes {
                    if self.folded(lane) {
                        out.push(Item::Fold(lane.name.clone()));
                    } else {
                        out.extend(lane.cards.iter().map(|c| Item::Card(c.key.clone())));
                    }
                }
                out
            }
        }
    }

    fn folded(&self, lane: &Lane) -> bool {
        FOLDED.contains(&lane.name.as_str())
            && !lane.cards.is_empty()
            && !self.open.contains(&lane.name)
    }

    /// The key row: what each key does here; `p publish` only while a record waits.
    fn keys(&self) -> String {
        let dot = theme::glyph(theme::SEP);
        let arrows = theme::glyph(ARROWS);
        match &self.view {
            View::Team(t) if t.pending > 0 => {
                format!("{arrows} a person {dot} enter their work {dot} p publish {dot} esc chat")
            }
            View::Team(_) => format!("{arrows} a person {dot} enter their work {dot} esc chat"),
            View::Kanban(_) => {
                format!("{arrows} a card {dot} enter opens {dot} n pin as next {dot} esc chat")
            }
            View::Start(st) => st.keys(),
        }
    }

    /// The place, exactly `h` lines, the status line last; the body scrolls to keep the
    /// selected row on screen.
    pub(crate) fn lines(
        &self,
        g: Grid,
        h: usize,
        project: Option<&str>,
        status: L,
        now: std::time::Instant,
    ) -> Vec<L> {
        if let View::Start(st) = &self.view {
            let keys = start::key_rows(g, &st.keys());
            let room = h.saturating_sub(2 + keys.len() + 2);
            let head = title(g, "Team", vec![styled(st.right(), Role::Quiet)]);
            return place(h, head, st.body(g, room, now), keys, status);
        }
        let selected = self.items().get(self.selected).cloned();
        let (head, body, at) = match &self.view {
            View::Team(t) => self.team_lines(g, t, selected.as_ref()),
            View::Kanban(b) => self.board_lines(g, b, selected.as_ref(), project),
            View::Start(_) => unreachable!("drawn above"),
        };
        let keys = (chrome::key_lines(&self.keys(), g.inner()).into_iter())
            .map(|k| Line::from(vec![pad(MARGIN), styled(k, Role::Quiet)]))
            .collect::<Vec<_>>();
        let room = h.saturating_sub(2 + keys.len() + 2);
        let skip = at.map_or(0, |at| (at + 1).saturating_sub(room));
        place(h, head, body.into_iter().skip(skip).collect(), keys, status)
    }

    fn team_lines(&self, g: Grid, t: &Team, sel: Option<&Item>) -> (L, Vec<L>, Option<usize>) {
        let role = match t.role.as_str() {
            "lead" => "you lead it",
            "member" => "you are a member",
            "reader" => "you read it",
            _ => "not joined",
        };
        let head = title(g, &cut(&t.name, g.inner()), vec![styled(role, Role::Quiet)]);
        let dot = format!(" {} ", theme::glyph(theme::SEP));
        let mut facts = vec![t.repository.clone()];
        facts.push(match (t.last_sync, t.syncing, t.offline) {
            (_, true, _) => "syncing".into(),
            (Some(at), _, false) => format!("synced {}", ago(self.now.saturating_sub(at))),
            (Some(at), _, true) => format!("offline, synced {}", ago(self.now.saturating_sub(at))),
            (None, _, true) => "never synced, offline".into(),
            (None, _, false) => "never synced".into(),
        });
        let active = t.people.iter().filter(|p| !p.left).count();
        facts.push(match active {
            1 => "1 person".into(),
            n => format!("{n} people"),
        });
        let at_margin = |text: String, role| Line::from(vec![pad(MARGIN), styled(text, role)]);
        let mut body = vec![at_margin(cut(&facts.join(&dot), g.inner()), Role::Quiet)];
        if t.merged {
            for l in chrome::wrap(MERGED_NOTE, g.measure()) {
                body.push(at_margin(l, Role::Attn));
            }
        }
        let mut at = None;
        if !t.people.is_empty() {
            body.push(Line::default());
            body.push(at_margin("people".into(), Role::Quiet));
            for p in &t.people {
                let lit = sel == Some(&Item::Person(p.account.clone()));
                if lit {
                    at = Some(body.len());
                }
                let me = t.account.as_deref() == Some(p.account.as_str());
                let name = if me { "you".into() } else { login(&p.account) };
                let mut spans = lead(lit);
                let role = if lit { Role::Strong } else { Role::Ink };
                spans.push(styled(pad_to(&cut(&name, 10), 10), role));
                spans.push(pad(2));
                spans.push(styled(if p.lead { "lead" } else { "    " }, Role::Quiet));
                if p.left {
                    spans.push(pad(2));
                    spans.push(styled("left the team", Role::Quiet));
                }
                body.push(Line::from(spans));
            }
        }
        if !t.directives.is_empty() {
            body.push(Line::default());
            body.push(at_margin("directives".into(), Role::Quiet));
            for d in &t.directives {
                let tw = if g.narrow {
                    g.inner().saturating_sub(4)
                } else {
                    34
                };
                let mut spans = vec![
                    pad(MARGIN + 2),
                    styled(theme::glyph(theme::PERSON), Role::Ink),
                    pad(1),
                ];
                let text = cut(&d.title, tw);
                if g.narrow {
                    spans.push(styled(text, Role::Ink));
                } else {
                    spans.push(styled(pad_to(&text, tw), Role::Ink));
                    let mut meta = vec![d.author.clone()];
                    meta.extend((!d.from.is_empty()).then(|| d.from.clone()));
                    meta.extend(d.important.then(|| "important".to_owned()));
                    let room = g.w.saturating_sub(chrome::width(&spans) + 2 + MARGIN);
                    spans.push(pad(2));
                    spans.push(styled(cut(&meta.join(", "), room), Role::Quiet));
                }
                body.push(Line::from(spans));
            }
        }
        if t.pending > 0 {
            body.push(Line::default());
            body.push(at_margin("waits for you".into(), Role::Quiet));
            let text = match t.pending {
                1 => "a work record of this session: files, symbols and the card, never your words. /team publish --view shows it whole.".to_owned(),
                n => format!("{n} work records: files, symbols and cards, never your words. /team publish --view shows them whole."),
            };
            let wait = theme::glyph(theme::WAIT);
            for (i, l) in chrome::wrap(&text, g.measure().saturating_sub(4))
                .into_iter()
                .enumerate()
            {
                body.push(Line::from(vec![
                    pad(MARGIN + 2),
                    if i == 0 {
                        styled(wait, Role::Attn)
                    } else {
                        pad(1)
                    },
                    pad(1),
                    styled(l, Role::Ink),
                ]));
            }
        }
        (head, body, at)
    }

    fn board_lines(
        &self,
        g: Grid,
        b: &Board,
        sel: Option<&Item>,
        project: Option<&str>,
    ) -> (L, Vec<L>, Option<usize>) {
        let right = project.map(|p| vec![styled(clean(p), Role::Quiet)]);
        let head = title(g, "Kanban", right.unwrap_or_default());
        let dot = format!(" {} ", theme::glyph(theme::SEP));
        let count: usize = b.lanes.iter().map(|l| l.cards.len()).sum();
        let mut facts = vec![
            b.repository
                .as_deref()
                .map_or_else(|| "every repository".into(), repo_name),
            match count {
                1 => "1 card".into(),
                n => format!("{n} cards"),
            },
        ];
        facts.extend(b.cached_age.map(|a| format!("synced {}", ago(a))));
        facts.push("cards move when the forge does".into());
        let mut body = vec![Line::from(vec![
            pad(MARGIN),
            styled(cut(&facts.join(&dot), g.inner()), Role::Quiet),
        ])];
        let mut at = None;
        for lane in &b.lanes {
            body.push(Line::default());
            let folded = self.folded(lane);
            let lit = folded && sel == Some(&Item::Fold(lane.name.clone()));
            if lit {
                at = Some(body.len());
            }
            let mut spans = lead(lit);
            spans.push(styled(lane.name.clone(), Role::Strong));
            let fold = if folded {
                format!("{dot}enter lists them")
            } else {
                String::new()
            };
            spans.push(styled(format!(" {}{fold}", lane.cards.len()), Role::Quiet));
            body.push(Line::from(spans));
            if folded {
                continue;
            }
            for c in &lane.cards {
                let lit = sel == Some(&Item::Card(c.key.clone()));
                if lit {
                    at = Some(body.len());
                }
                body.push(self.card_row(g, c, lit));
                // CH6 (§7.3): the lit card says where it came from, whole
                if let (true, Some(from)) = (lit, &c.from) {
                    body.extend(chrome::row(
                        g,
                        None,
                        crate::chats::words::FROM,
                        vec![styled(from.clone(), Role::Ink)],
                        vec![],
                    ));
                }
            }
        }
        (head, body, at)
    }

    /// `#51   Store compaction on startup   Ana   2d   ! stalled 9 days`; narrow: number and
    /// title. The title is cut, never the number.
    fn card_row(&self, g: Grid, c: &Card, lit: bool) -> L {
        let mut spans = lead(lit);
        spans.push(styled(
            pad_to(&c.number, 4),
            if lit { Role::Strong } else { Role::Quiet },
        ));
        spans.push(pad(2));
        let days = c.since.map(|s| self.now.saturating_sub(s));
        let right = match (c.stalled, days) {
            (true, Some(d)) => vec![styled(format!("! stalled {} days", d / 86_400), Role::Attn)],
            (true, None) => vec![styled("! stalled", Role::Attn)],
            _ => Vec::new(),
        };
        if g.narrow {
            let room = g.w.saturating_sub(chrome::width(&spans) + MARGIN);
            spans.push(styled(cut(&c.title, room), Role::Ink));
            return Line::from(spans);
        }
        let tw = 36;
        spans.push(styled(pad_to(&cut(&c.title, tw), tw), Role::Ink));
        let who = c.who.join(", ");
        if !who.is_empty() || days.is_some() {
            spans.push(pad(2));
            spans.push(styled(pad_to(&cut(&who, 9), 9), Role::Quiet));
            spans.push(pad(2));
            spans.push(styled(
                pad_to(&days.map(age).unwrap_or_default(), 3),
                Role::Quiet,
            ));
        }
        lr(spans, right, g.w)
    }
}

/// T48-019's note, as the Team place says it (`hae_team::views::MERGED_NOTE`, word for word).
const MERGED_NOTE: &str = "the team history has merge commits: which record came first across merged branches is not guaranteed; require a linear history on the team branch";

/// `TeamStatus` → [`Team`]; `None` without a team (the reply's text says so).
fn team(d: &Value) -> Option<Team> {
    let info = d.get("team")?.as_object()?;
    d.get("publish")?;
    let name = info.get("name").map(s).filter(|n| !n.is_empty());
    let name = name.or_else(|| info.get("key").map(s)).unwrap_or_default();
    let people = (d["people"].as_array().into_iter().flatten())
        .filter_map(|p| {
            Some(Person {
                account: p["account"].as_str()?.to_owned(),
                lead: p["role"] == "lead",
                left: p["status"] == "left",
            })
        })
        .collect();
    let directives = (d["directives"].as_array().into_iter().flatten())
        .filter(|r| matches!(r["state"].as_str(), Some("new" | "live")))
        .map(|r| Directive {
            title: clean(&s(&r["title"])),
            author: login(&s(&r["author"])),
            from: clean(&s(&r["valid_from"])),
            important: r["priority"] == "important",
        })
        .collect();
    Some(Team {
        name: clean(&name),
        role: s(&d["role"]),
        account: d["account"].as_str().map(str::to_owned),
        repository: repo_name(&s(&info["repository"])),
        last_sync: d["last_sync"].as_u64(),
        syncing: d["syncing"].as_bool().unwrap_or(false),
        offline: d["offline"].as_bool().unwrap_or(false),
        merged: d["merged"].as_bool().unwrap_or(false),
        people,
        directives,
        pending: d["pending_publish"].as_array().map_or(0, |rows| {
            // One of another folder is published there.
            rows.iter().filter(|p| p["folder"].is_null()).count()
        }),
    })
}

/// `Board` → [`Board`], lanes in [`LANES`] order.
fn board(d: &Value) -> Option<Board> {
    let lanes = d.get("lanes")?.as_array()?;
    let lane = |name: &str| -> Lane {
        let cards = (lanes.iter())
            .filter(|l| l["lane"] == name)
            .flat_map(|l| l["cards"].as_array().into_iter().flatten())
            .filter_map(|c| {
                Some(Card {
                    key: c["key"].as_str()?.to_owned(),
                    number: match (c["number"].as_u64(), d["repository"].as_str()) {
                        (None, _) => String::new(),
                        (Some(n), Some(_)) => format!("#{n}"),
                        (Some(n), None) => {
                            clean(&format!("{}#{n}", repo_name(&s(&c["repository"]))))
                        }
                    },
                    title: clean(&s(&c["title"])),
                    who: (c["assignees"].as_array().into_iter().flatten())
                        .filter_map(|a| a.as_str().map(login))
                        .collect(),
                    since: c["since"].as_u64(),
                    stalled: c["stalled"].as_bool().unwrap_or(false),
                    from: crate::chats::came_from(c),
                })
            })
            .collect();
        Lane {
            name: name.to_owned(),
            cards,
        }
    };
    Some(Board {
        repository: d["repository"].as_str().map(str::to_owned),
        cached_age: d["cached_age"].as_u64(),
        lanes: LANES.iter().map(|n| lane(n)).collect(),
    })
}

/// Unix seconds now, for a reply's ages.
pub(crate) fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl AppState {
    /// A key for the open place; `None` when none is open. Esc goes back to the chat; ↑↓ move;
    /// Enter opens the person's work or the card in the map (`/knowledge open`, as the web's
    /// Team page does), or lists a folded lane; `p` publishes the waiting work record; `n` pins
    /// the card as next. An action leaves the place, so its reply is read in the chat.
    pub(crate) fn team_key(
        &mut self,
        key: &KeyEvent,
        action: Option<Action>,
    ) -> Option<Option<Op>> {
        let is_start = self.team_place.as_ref()?.is_start();
        if action == Some(Action::Exit) {
            return Some(self.shutdown());
        }
        if is_start {
            return Some(self.start_key(key, action));
        }
        let place = self.team_place.as_mut()?;
        let items = place.items();
        let count = items.len().max(1);
        let item = items.get(place.selected).cloned();
        let command = |name: &str, args: String| {
            Some(Op::Command {
                name: name.into(),
                args,
            })
        };
        let op = match key.code {
            _ if action == Some(Action::InputClear) => {
                self.team_place = None;
                None
            }
            _ if !key.modifiers.is_empty() => None,
            KeyCode::Esc => {
                self.team_place = None;
                None
            }
            KeyCode::Up => {
                place.selected = (place.selected + count - 1) % count;
                None
            }
            KeyCode::Down => {
                place.selected = (place.selected + 1) % count;
                None
            }
            KeyCode::Enter => match item {
                Some(Item::Fold(lane)) => {
                    place.open.push(lane);
                    None
                }
                // TD7: the map opens on its first page, then goes to the person or the card
                Some(Item::Person(account)) => {
                    self.team_place = None;
                    let key = account.trim_start_matches("acct:");
                    self.map_then = Some(format!("person:{key}"));
                    command("knowledge", String::new())
                }
                Some(Item::Card(card)) => {
                    self.team_place = None;
                    self.map_then = Some(card);
                    command("knowledge", String::new())
                }
                None => None,
            },
            KeyCode::Char('p') if matches!(&place.view, View::Team(t) if t.pending > 0) => {
                self.team_place = None;
                command("team", "publish".into())
            }
            KeyCode::Char('n') => match item {
                Some(Item::Card(card)) => {
                    self.team_place = None;
                    command("card", format!("pin {card} next"))
                }
                _ => None,
            },
            _ => None,
        };
        self.dirty = true;
        Some(op)
    }

    /// TS2: a key in the start place. Enter sends what the screen offers (Look, the confirm once
    /// the plan's end was drawn and 300 ms passed, Look again); `f` asks the forge for its people;
    /// `r` reads `/team` again; `e` and `j` put a command in the composer to edit; `n` after a
    /// result opens a new chat; PgDn/PgUp and ↑↓ scroll; Esc goes back, then to the chat.
    fn start_key(&mut self, key: &KeyEvent, action: Option<Action>) -> Option<Op> {
        let now = (self.clock)();
        let Some(TeamPlace {
            view: View::Start(st),
            ..
        }) = self.team_place.as_mut()
        else {
            return None;
        };
        let team = |args: String| {
            Some(Op::Command {
                name: "team".into(),
                args,
            })
        };
        self.dirty = true;
        if action == Some(Action::InputClear) {
            self.team_place = None;
            return None;
        }
        if !key.modifiers.is_empty() && key.code != KeyCode::Enter {
            return None;
        }
        match key.code {
            KeyCode::Esc => {
                if !st.back() {
                    self.team_place = None;
                }
                None
            }
            KeyCode::Enter if key.modifiers.is_empty() => st.enter(now).and_then(team),
            KeyCode::PageDown => {
                st.page(true);
                None
            }
            KeyCode::PageUp => {
                st.page(false);
                None
            }
            KeyCode::Down => {
                st.scroll = st.scroll.saturating_add(1);
                None
            }
            KeyCode::Up => {
                st.scroll = st.scroll.saturating_sub(1);
                None
            }
            KeyCode::Char('f') if st.ask_forge() => team("people --forge".into()),
            KeyCode::Char('r') if matches!(st.screen, start::Screen::Home) => team(String::new()),
            KeyCode::Char(c @ ('e' | 'j')) if matches!(st.screen, start::Screen::Home) => {
                let line = st.edit(c == 'j');
                self.team_place = None;
                self.input = crate::app::new_input();
                self.input.insert_str(line);
                None
            }
            KeyCode::Char('n') if st.is_done() => {
                self.team_place = None;
                Some(Op::Command {
                    name: "new".into(),
                    args: String::new(),
                })
            }
            _ => None,
        }
    }

    /// The open place's lines for a frame of `area`'s size, or `None`.
    pub(crate) fn team_place_lines(&self, w: u16, h: u16, status: L) -> Option<Vec<L>> {
        let place = self.team_place.as_ref()?;
        let project = self.project.as_ref().map(|p| p.name.as_str());
        Some(place.lines(
            Grid::chat(w),
            usize::from(h),
            project,
            status,
            (self.clock)(),
        ))
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod start_tests;
