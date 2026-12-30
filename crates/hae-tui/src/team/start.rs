//! TS2 (docs/design/V0.3.1.md §12, TUI-DESIGN.md §4.20): the Team place before there is a team,
//! drawn from the engine's replies (`/team` with no team open, `/team start|join … --plan`,
//! `--confirm`, `/team people --forge`: `hae_team::start`'s shapes, read here as JSON) as the
//! terminal mock `examples/team_mock` draws it. Nothing leaves the machine until Enter on Look or
//! `f`; nothing is written until Enter on the plan, which acts only after its last line was drawn
//! and 300 ms passed (TUI rule 1). Author names, logins, a roster's names and a forge's words are
//! other people's text: every one passes `visible` and stands in its own column.

use std::cell::Cell;
use std::time::{Duration, Instant};

use ratatui::text::Line;
use serde_json::Value;

use super::clean;
use crate::chrome::{self, Grid, L, MARGIN, cut, exact, lead, pad, pad_to, row, styled, wrap};
use crate::theme::{self, Role};

/// How long the end of a plan stands on screen before Enter confirms it.
pub(crate) const SETTLE: Duration = Duration::from_millis(300);

/// Every word the place shows, in one place (the mock is not reviewed yet: a change is here).
mod words {
    pub const WHAT: &str = "A team shares what sessions worked on (the repository, branch, files, commits and the card), never what was said. It travels through one git repository on your forge, signed; your prompts, the answers, tool output and file contents never leave this machine.";
    pub const WHAT_SHORT: &str = "A team shares what sessions worked on, never what was said, through one git repository on your forge. Your prompts and the answers never leave this machine.";
    pub const NOT_DONE: &str = "not done";
    pub const END: &str = "end of the plan";
    pub const UNVERIFIED: &str =
        "named in the team's roster, not yet verified here: joining checks every signature";
}

fn s(v: &Value) -> String {
    clean(v.as_str().unwrap_or_default())
}
fn opt(v: &Value) -> Option<String> {
    v.as_str().map(clean)
}
fn strs(v: &Value) -> Vec<String> {
    (v.as_array().into_iter().flatten())
        .filter_map(|x| x.as_str().map(clean))
        .collect()
}
/// `github.com/acme/x` or `https://github.com/acme/x` → `acme/x`.
fn slug(repository: &str) -> String {
    let repository = hae_protocol::text::safe_url(repository);
    let bare = repository
        .split_once("://")
        .map_or(&*repository, |(_, r)| r);
    let rest = bare.split_once('/').map_or("", |(_, r)| r);
    rest.trim_end_matches(".git").to_owned()
}
fn host(repository: &str) -> String {
    let repository = hae_protocol::text::safe_url(repository);
    let bare = repository
        .split_once("://")
        .map_or(&*repository, |(_, r)| r);
    bare.split('/').next().unwrap_or_default().to_owned()
}
fn last_part(slug: &str) -> String {
    slug.rsplit('/').next().unwrap_or(slug).to_owned()
}

/// `2026-12-21` → `21 Dec`, or `2 Jun 2025` in another year than `year`.
fn day(iso: &str, year: i64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mut it = iso.split('-').map(|p| p.parse::<i64>().ok());
    match (
        it.next().flatten(),
        it.next().flatten(),
        it.next().flatten(),
    ) {
        (Some(y), Some(m @ 1..=12), Some(d)) if y == year => {
            format!("{d} {}", MONTHS[m as usize - 1])
        }
        (Some(y), Some(m @ 1..=12), Some(d)) => format!("{d} {} {y}", MONTHS[m as usize - 1]),
        _ => iso.to_owned(),
    }
}

/// The civil year of a Unix time (Howard Hinnant's days-to-civil).
fn year_of(unix: u64) -> i64 {
    let z = (unix / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    yoe + era * 400 + i64::from(m <= 2)
}

/// `/team` with no team open (`TeamStart`).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Home {
    state: String,
    project: String,
    repository: Option<String>,
    host: Option<String>,
    gitea: bool,
    account: Option<String>,
    token_env: Option<String>,
    sign_in: Option<String>,
    configured: Option<String>,
    suggested: Option<String>,
    new_repository: Option<String>,
    config_file: String,
    authors: Vec<(String, u64, String)>,
    /// Names in the history beyond the list.
    more: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Step {
    place: String,
    what: String,
    files: Vec<String>,
}

/// `TeamPlan`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Plan {
    verb: String,
    repository: String,
    account: String,
    found: String,
    role: String,
    team: Option<(String, Vec<String>, u64)>,
    scope: Vec<String>,
    steps: Vec<Step>,
    not_done: Vec<String>,
    blocked: Option<(String, String)>,
    hash: Option<String>,
    lead_keys: Vec<String>,
}

/// `TeamDone`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Done {
    verb: String,
    repository: String,
    branch: String,
    commit: String,
    config_file: String,
    config_written: bool,
    next: Vec<(String, Option<String>)>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Screen {
    Home,
    Plan(Plan),
    Done(Done),
    /// A confirm refused: its reason and sentence.
    Refused(String, String),
}

/// What one `/team` reply carried.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Part {
    Home(Home),
    Plan(Plan),
    Done(Done),
    Refused(String, String),
    Forge(Result<Vec<(String, String)>, String>),
}

/// The start place: the start data (when `/team` was read), the screen, the forge's people.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Start {
    home: Option<Home>,
    pub(crate) screen: Screen,
    forge: Option<Result<Vec<(String, String)>, String>>,
    /// `f` was pressed: the next refusal is the forge's answer about its people.
    asked: bool,
    /// The last plan (verb, address, fingerprints): what Enter on a refusal looks at again.
    last: Option<Plan>,
    /// Lines scrolled (the plan, the people).
    pub(crate) scroll: usize,
    /// When the plan's last line was first drawn (TUI rule 1).
    end_at: Cell<Option<Instant>>,
    /// When Enter was last pressed here (T59-006): a held key repeats as presses.
    last_enter: Option<Instant>,
    /// How many lines fit last frame, for PgDn.
    room: Cell<usize>,
    now: u64,
}

/// A `/team` reply's data → the part it carries, or `None` (a team's status, another shape).
pub(crate) fn part(d: &Value) -> Option<Part> {
    if let Some(st) = d.get("start") {
        let a = &st["authors"];
        return Some(Part::Home(Home {
            state: st["state"].as_str()?.to_owned(),
            project: s(&st["project"]),
            repository: opt(&st["repository"]),
            host: opt(&st["host"]),
            gitea: st["kind"] == "gitea",
            account: st["signed_in"]["account"]
                .as_str()
                .map(|a| clean(a.trim_start_matches("acct:"))),
            token_env: opt(&st["signed_in"]["token_env"]),
            sign_in: opt(&st["sign_in"]),
            configured: opt(&st["configured"]),
            suggested: opt(&st["suggested"]),
            new_repository: opt(&st["new_repository"]),
            config_file: s(&st["config_file"]),
            authors: (a["people"].as_array().into_iter().flatten())
                .filter_map(|p| {
                    Some((
                        clean(&p["name"].as_str()?.chars().take(100).collect::<String>()),
                        p["commits"].as_u64().unwrap_or(0),
                        s(&p["last"]),
                    ))
                })
                .take(200)
                .collect(),
            more: a["more"].as_u64().unwrap_or(0),
        }));
    }
    if let Some(p) = d.get("plan") {
        let t = &p["team"];
        return Some(Part::Plan(Plan {
            verb: p["verb"].as_str()?.to_owned(),
            repository: s(&p["repository"]),
            account: s(&p["account"]).trim_start_matches("acct:").to_owned(),
            found: s(&p["found"]),
            role: s(&p["role"]),
            team: t["name"].as_str().map(|name| {
                let mut leads = strs(&t["leads"]);
                leads.truncate(20);
                (clean(name), leads, t["members"].as_u64().unwrap_or(0))
            }),
            scope: strs(&p["scope"]),
            steps: (p["steps"].as_array().into_iter().flatten())
                .map(|x| Step {
                    place: s(&x["where"]),
                    what: s(&x["what"]),
                    files: strs(&x["files"]),
                })
                .collect(),
            not_done: strs(&p["not_done"]),
            blocked: p["blocked"]["reason"]
                .as_str()
                .map(|r| (r.to_owned(), s(&p["blocked"]["text"]))),
            hash: p["hash"].as_str().map(str::to_owned),
            lead_keys: strs(&p["lead_keys"]),
        }));
    }
    if let Some(x) = d.get("done") {
        return Some(Part::Done(Done {
            verb: x["verb"].as_str()?.to_owned(),
            repository: s(&x["repository"]),
            branch: s(&x["branch"]),
            commit: s(&x["commit"]),
            config_file: s(&x["config_file"]),
            config_written: x["config_written"].as_bool().unwrap_or(false),
            next: (x["next"].as_array().into_iter().flatten())
                .map(|n| (s(&n["what"]), opt(&n["copy"])))
                .collect(),
        }));
    }
    if let Some(c) = d.get("collaborators") {
        let people = (c["people"].as_array().into_iter().flatten())
            .filter_map(|p| Some((clean(p["login"].as_str()?), s(&p["role"]))))
            .take(200)
            .collect();
        return Some(Part::Forge(Ok(people)));
    }
    let r = d.get("refused")?;
    Some(Part::Refused(
        r["reason"].as_str()?.to_owned(),
        s(&r["text"]),
    ))
}

impl Start {
    pub(crate) fn new(part: Part, now: u64) -> Start {
        let mut st = Start {
            home: None,
            screen: Screen::Home,
            forge: None,
            asked: false,
            last: None,
            scroll: 0,
            end_at: Cell::new(None),
            last_enter: None,
            room: Cell::new(0),
            now,
        };
        st.apply(part);
        st
    }

    /// A reply read while the place is open: it moves the place on, keeping what it knew.
    pub(crate) fn merge(&mut self, old: Start) {
        self.home = self.home.take().or(old.home);
        self.last = self.last.take().or(old.last);
        // the forge's answer about its people (a list, or a refusal after `f`) keeps the page
        let forge_answer = self.forge.is_some()
            || (matches!(self.screen, Screen::Refused(..))
                && old.asked
                && matches!(old.screen, Screen::Home));
        if forge_answer {
            if let Screen::Refused(_, text) = &self.screen {
                self.forge = Some(Err(text.clone()));
            }
            self.screen = old.screen;
            self.scroll = old.scroll;
        }
        self.forge = self.forge.take().or(old.forge);
    }

    fn apply(&mut self, part: Part) {
        match part {
            Part::Home(h) => self.home = Some(h),
            Part::Plan(p) => {
                self.last = Some(p.clone());
                self.screen = Screen::Plan(p);
            }
            Part::Done(d) => self.screen = Screen::Done(d),
            Part::Refused(r, t) => self.screen = Screen::Refused(r, t),
            Part::Forge(f) => self.forge = Some(f),
        }
    }

    /// The command Enter sends here, if any, and whether it may be sent at `now`.
    pub(crate) fn enter(&mut self, now: Instant) -> Option<String> {
        // T59-006: an Enter closer than SETTLE to the one before it is a held key's repeat.
        let repeat = self
            .last_enter
            .is_some_and(|t| now.saturating_duration_since(t) < SETTLE);
        self.last_enter = Some(now);
        match &self.screen {
            Screen::Home => {
                let h = self.home.as_ref()?;
                match h.state.as_str() {
                    "ready" => Some(format!("start {} --plan", h.suggested.as_deref()?)),
                    "configured" => Some(format!("join {} --plan", h.configured.as_deref()?)),
                    _ => None,
                }
            }
            Screen::Plan(p) => match &p.blocked {
                Some((r, _)) if r == "already_team" => {
                    Some(format!("join {} --plan", p.repository))
                }
                Some(_) => Some(plan_args(p, "--plan")),
                // TUI rule 1: the last line drawn, then 300 ms
                None => {
                    let seen = self.end_at.get()?;
                    if repeat || now.saturating_duration_since(seen) < SETTLE {
                        return None;
                    }
                    Some(plan_args(p, &format!("--confirm {}", p.hash.as_deref()?)))
                }
            },
            Screen::Refused(..) => self.last.as_ref().map(|p| plan_args(p, "--plan")),
            Screen::Done(_) => None,
        }
    }

    /// `f`: the forge's collaborators, where a forge is signed in and none were asked yet.
    pub(crate) fn ask_forge(&mut self) -> bool {
        let ok = matches!(self.screen, Screen::Home)
            && self.forge.is_none()
            && (self.home.as_ref()).is_some_and(|h| h.state == "ready" || h.state == "configured");
        self.asked |= ok;
        ok
    }

    /// Esc: back from a plan or a refusal to the start page; `false` when the place should close.
    pub(crate) fn back(&mut self) -> bool {
        if matches!(self.screen, Screen::Plan(_) | Screen::Refused(..)) && self.home.is_some() {
            self.screen = Screen::Home;
            self.scroll = 0;
            self.end_at.set(None);
            return true;
        }
        false
    }

    pub(crate) fn page(&mut self, down: bool) {
        let step = self.room.get().saturating_sub(2).max(1);
        self.scroll = if down {
            self.scroll + step
        } else {
            self.scroll.saturating_sub(step)
        };
    }

    /// The command line the composer gets for `e` (edit the address) or `j` (join by address).
    pub(crate) fn edit(&self, join: bool) -> String {
        let h = self.home.as_ref();
        if join {
            return "/team join ".to_owned();
        }
        let address = h.and_then(|h| h.suggested.clone()).unwrap_or_default();
        format!("/team start {address} --plan")
    }

    pub(crate) fn is_done(&self) -> bool {
        matches!(self.screen, Screen::Done(_))
    }

    pub(crate) fn keys(&self) -> String {
        let dot = theme::glyph(theme::SEP);
        let h = self.home.as_ref();
        let host = h.and_then(|h| h.host.clone()).unwrap_or_default();
        let keys: Vec<String> = match &self.screen {
            Screen::Home => match h.map(|h| h.state.as_str()) {
                Some("ready") => {
                    let mut k = vec![
                        format!("enter look (asks {host})"),
                        "e edit".into(),
                        "j join".into(),
                    ];
                    if self.forge.is_none() {
                        k.push(format!("f ask {} who can push", forge_name(h)));
                    }
                    k.push(format!("{} people", theme::glyph(super::ARROWS)));
                    k.push("esc chat".into());
                    k
                }
                Some("configured") => vec![
                    format!("enter look at this team (asks {host})"),
                    "e start another".into(),
                    "f ask who can push".into(),
                    "esc chat".into(),
                ],
                Some("not_signed_in") => vec![
                    "r check again (sends nothing)".into(),
                    "j join".into(),
                    "esc chat".into(),
                ],
                Some("no_repository") => {
                    vec!["j join a team by its address".into(), "esc chat".into()]
                }
                _ => vec!["j join by address".into(), "esc chat".into()],
            },
            Screen::Plan(p) => match &p.blocked {
                Some((r, _)) if r == "already_team" => {
                    vec!["enter join this team".into(), "esc back".into()]
                }
                Some(_) => vec!["enter look again".into(), "esc back".into()],
                None if p.verb == "start" => {
                    vec!["enter start the team".into(), "esc back".into()]
                }
                None => vec!["enter join the team".into(), "esc back".into()],
            },
            Screen::Refused(..) => vec!["enter look again".into(), "esc back".into()],
            Screen::Done(_) => vec!["n new chat".into(), "esc chat".into()],
        };
        keys.join(&format!(" {dot} "))
    }

    /// The title row's meta.
    pub(crate) fn right(&self) -> &'static str {
        match &self.screen {
            Screen::Home => "no team yet",
            Screen::Plan(p) if p.blocked.is_some() => "nothing written",
            Screen::Plan(_) => "nothing written yet",
            Screen::Refused(..) => "not written",
            Screen::Done(_) => "",
        }
    }

    /// The body for a frame with `room` lines of it; the plan scrolls and marks when its end was
    /// drawn.
    pub(crate) fn body(&self, g: Grid, room: usize, now: Instant) -> Vec<L> {
        self.room.set(room);
        let year = year_of(self.now);
        match &self.screen {
            Screen::Home => match &self.home {
                // the 40-column frame drops nothing: a page longer than the room scrolls
                Some(h) => {
                    let all = self.home_lines(g, h, room, year);
                    if all.len() <= room {
                        return all;
                    }
                    let all = self.home_lines(g, h, 0, year);
                    window(g, all, room, self.scroll, "esc chat", "").0
                }
                None => text(g, "/team did not answer the start data", Role::Quiet),
            },
            Screen::Plan(p) if p.blocked.is_some() => blocked_lines(g, p, self.home.as_ref()),
            Screen::Plan(p) => {
                let action = if p.verb == "start" {
                    "start the team"
                } else {
                    "join the team"
                };
                let (v, at_end) = window(
                    g,
                    plan_lines(g, p, self.home.as_ref()),
                    room,
                    self.scroll,
                    &format!("enter {action}"),
                    "enter waits for the last line",
                );
                if at_end {
                    self.seen_end(now);
                }
                v
            }
            Screen::Refused(reason, t) => refused_lines(g, reason, t, self.last.as_ref()),
            Screen::Done(d) => done_lines(g, d, self.home.as_ref()),
        }
    }

    fn seen_end(&self, now: Instant) {
        if self.end_at.get().is_none() {
            self.end_at.set(Some(now));
        }
    }

    fn home_lines(&self, g: Grid, h: &Home, room: usize, year: i64) -> Vec<L> {
        let what = if g.narrow {
            words::WHAT_SHORT
        } else {
            words::WHAT
        };
        let host = h.host.clone().unwrap_or_default();
        let slug_ = h.repository.as_deref().map(slug).unwrap_or_default();
        let mut b = Vec::new();
        let mut people = true;
        match h.state.as_str() {
            "no_repository" => {
                b.extend(head(g, "A team follows work in a git repository"));
                b.extend(text(g, what, Role::Quiet));
                b.push(Line::default());
                b.extend(text(
                    g,
                    &format!(
                        "This folder, {}, is not in one, so there is no repository to start a team for.",
                        h.project
                    ),
                    Role::Ink,
                ));
                people = false;
            }
            "no_remote" => {
                b.extend(head(g, "This repository has no remote"));
                b.extend(text(g, what, Role::Quiet));
                b.push(Line::default());
                b.extend(text(
                    g,
                    "Without a remote a team cannot tell which repository this is. Add the one your team pushes to:",
                    Role::Ink,
                ));
                b.extend(command(g, "git remote add origin <address>"));
            }
            "unsupported_forge" => {
                b.extend(head(g, &format!("Teams do not work on {host}")));
                b.extend(text(g, what, Role::Quiet));
                b.push(Line::default());
                b.extend(text(
                    g,
                    &format!(
                        "Teams work on GitHub and on your own Gitea. This repository is on {host}. If it is your own Gitea, add it first in the web page (hae serve --open): Settings › Team and forges › Add your own Gitea."
                    ),
                    Role::Ink,
                ));
            }
            "enterprise" => {
                b.extend(head(g, "GitHub Enterprise is not supported for teams"));
                b.extend(text(g, what, Role::Quiet));
                b.push(Line::default());
                b.extend(text(
                    g,
                    &format!(
                        "This repository is on {host}. Teams on GitHub Enterprise are not supported in 0.3.1; github.com and your own Gitea are."
                    ),
                    Role::Ink,
                ));
            }
            "not_signed_in" => {
                b.extend(head(g, &format!("Start a team for {slug_}")));
                b.extend(text(g, what, Role::Quiet));
                b.push(Line::default());
                b.extend(fact(g, "repo", h.repository.as_deref().unwrap_or_default()));
                b.extend(fact(g, "signed", "not yet"));
                b.push(Line::default());
                b.extend(text(
                    g,
                    &format!(
                        "Sign in to {host} first: the team's files go there as you. In a terminal:"
                    ),
                    Role::Attn,
                ));
                if let Some(cmd) = &h.sign_in {
                    b.extend(command(g, cmd));
                }
            }
            "configured" => {
                b.extend(head(g, "Join the team your settings name"));
                b.extend(text(
                    g,
                    &format!(
                        "Your settings name the team {} ({}), and this machine has not joined it yet.",
                        h.configured.as_deref().unwrap_or_default(),
                        h.config_file
                    ),
                    Role::Ink,
                ));
                b.push(Line::default());
                b.extend(fact(g, "you", &you(h)));
            }
            _ => {
                b.extend(head(g, &format!("Start a team for {slug_}")));
                b.extend(text(g, what, Role::Quiet));
                b.push(Line::default());
                b.extend(fact(g, "repo", h.repository.as_deref().unwrap_or_default()));
                b.extend(fact(g, "you", &you(h)));
                b.extend(fact(g, "team", h.suggested.as_deref().unwrap_or_default()));
                let page = h.new_repository.clone().unwrap_or_default();
                let note = if g.narrow {
                    format!("empty; make it first: {page}")
                } else {
                    format!(
                        "an empty repository for the team's files, made first on {}: {page}",
                        forge_name(Some(h))
                    )
                };
                let indent = if g.narrow { MARGIN + 4 } else { g.vcol() };
                for l in wrap(&note, g.w.saturating_sub(indent + MARGIN)) {
                    b.push(Line::from(vec![pad(indent), styled(l, Role::Quiet)]));
                }
            }
        }
        if !people {
            return b;
        }
        let forge = self.forge_lines(g, h);
        let left = room.saturating_sub(b.len() + forge.len());
        b.extend(self.people_lines(g, h, left, year));
        b.extend(forge);
        b
    }

    /// The history's people in `room` lines: a label, rows from `scroll`, then how many more.
    fn people_lines(&self, g: Grid, h: &Home, room: usize, year: i64) -> Vec<L> {
        let dot = theme::glyph(theme::SEP);
        let total = h.authors.len() + h.more as usize;
        let label = text(
            g,
            &format!("people in this repository {dot} from this clone's history {dot} not members"),
            Role::Quiet,
        );
        if room < label.len() + 3 {
            let one = format!(
                "{} in the history {dot} pgdn",
                match total {
                    1 => "1 person".to_owned(),
                    n => format!("{n} people"),
                }
            );
            return vec![Line::from(vec![
                pad(MARGIN),
                styled(cut(&one, g.inner()), Role::Quiet),
            ])];
        }
        let mut out = vec![Line::default()];
        out.extend(label);
        if h.authors.is_empty() {
            out.extend(text(g, "no commits yet, so nobody is listed", Role::Quiet));
            return out;
        }
        let name_w = if g.narrow {
            g.inner().saturating_sub(7)
        } else {
            28
        };
        let from = self.scroll.min(h.authors.len().saturating_sub(1));
        let rows: Vec<L> = (h.authors.iter().skip(from))
            .map(|(name, commits, last)| {
                let mut spans = vec![
                    pad(MARGIN),
                    styled(pad_to(&cut(name, name_w), name_w), Role::Ink),
                    pad(2),
                ];
                if g.narrow {
                    spans.push(styled(format!("{commits:>5}"), Role::Quiet));
                } else {
                    let unit = if *commits == 1 { "commit" } else { "commits" };
                    spans.push(styled(format!("{commits:>5} {unit}"), Role::Quiet));
                    spans.push(pad(2));
                    spans.push(styled(format!("last {}", day(last, year)), Role::Quiet));
                }
                Line::from(spans)
            })
            .collect();
        let left = room.saturating_sub(out.len());
        let shown_before = from;
        let more = total.saturating_sub(shown_before + rows.len());
        if rows.len() + usize::from(more > 0) <= left {
            out.extend(rows);
            if more > 0 {
                out.push(quiet(g, &format!("and {more} more {dot} pgdn")));
            }
        } else {
            let show = left.saturating_sub(1);
            let hidden = total - shown_before - show.min(rows.len());
            out.extend(rows.into_iter().take(show));
            out.push(quiet(g, &format!("and {hidden} more {dot} pgdn")));
        }
        out
    }

    fn forge_lines(&self, g: Grid, h: &Home) -> Vec<L> {
        let dot = theme::glyph(theme::SEP);
        match &self.forge {
            None => Vec::new(),
            Some(Err(t)) => [vec![Line::default()], text(g, t, Role::Attn)].concat(),
            Some(Ok(list)) => {
                let host = h.host.clone().unwrap_or_default();
                let mut out = vec![Line::default()];
                out.extend(text(
                    g,
                    &format!("on {} {dot} from {host} just now", forge_name(Some(h))),
                    Role::Quiet,
                ));
                for (login, role) in list {
                    let role = if role.is_empty() {
                        "collaborator"
                    } else {
                        role
                    };
                    out.push(Line::from(vec![
                        pad(MARGIN),
                        styled(pad_to(&cut(login, 14), 14), Role::Ink),
                        pad(2),
                        styled(role.to_owned(), Role::Quiet),
                    ]));
                }
                out
            }
        }
    }
}

/// `all` in `room` lines from `scroll`; a longer one ends in "lines a-b of n · …", saying what
/// the end allows or what waits for it. Whether the last line is on screen.
fn window(
    g: Grid,
    all: Vec<L>,
    room: usize,
    scroll: usize,
    end: &str,
    before: &str,
) -> (Vec<L>, bool) {
    let total = all.len();
    if total <= room {
        return (all, true);
    }
    let show = room.saturating_sub(1).max(1);
    let from = scroll.min(total - show);
    let at_end = from + show >= total;
    let dot = theme::glyph(theme::SEP);
    let note = if at_end {
        format!("lines {}-{total} of {total} {dot} the end: {end}", from + 1)
    } else {
        let before = if before.is_empty() {
            String::new()
        } else {
            format!("; {before}")
        };
        format!(
            "lines {}-{} of {total} {dot} pgdn scrolls{before}",
            from + 1,
            from + show
        )
    };
    let mut v: Vec<L> = all.into_iter().skip(from).take(show).collect();
    v.push(Line::from(vec![
        pad(MARGIN),
        styled(cut(&note, g.inner()), Role::Attn),
    ]));
    (v, at_end)
}

fn forge_name(h: Option<&Home>) -> &'static str {
    if h.is_some_and(|h| h.gitea) {
        "Gitea"
    } else {
        "GitHub"
    }
}

fn you(h: &Home) -> String {
    match (&h.account, &h.token_env) {
        (Some(a), _) => a.clone(),
        (None, Some(v)) => format!("a token in ${v}"),
        _ => String::new(),
    }
}

/// `start|join <address> [--lead-key …] <mode>`: the plan's own words again.
fn plan_args(p: &Plan, mode: &str) -> String {
    let keys: String = p
        .lead_keys
        .iter()
        .map(|k| format!(" --lead-key {k}"))
        .collect();
    format!("{} {}{keys} {mode}", p.verb, p.repository)
}

fn head(g: Grid, t: &str) -> Vec<L> {
    (wrap(t, g.inner()).into_iter())
        .map(|l| Line::from(vec![pad(MARGIN), styled(l, Role::Strong)]))
        .collect()
}
fn text(g: Grid, t: &str, r: Role) -> Vec<L> {
    (wrap(t, g.measure()).into_iter())
        .map(|l| Line::from(vec![pad(MARGIN), styled(l, r)]))
        .collect()
}
fn quiet(g: Grid, t: &str) -> L {
    Line::from(vec![pad(MARGIN), styled(cut(t, g.inner()), Role::Quiet)])
}
/// What runs or is copied: whole, wrapped at any character, never cut.
fn command(g: Grid, t: &str) -> Vec<L> {
    (exact(t, g.inner().saturating_sub(2)).into_iter())
        .map(|l| Line::from(vec![pad(MARGIN + 2), styled(l, Role::Strong)]))
        .collect()
}
fn fact(g: Grid, label: &str, value: &str) -> Vec<L> {
    row(
        g,
        None,
        label,
        vec![styled(value.to_owned(), Role::Ink)],
        vec![],
    )
}
fn numbered(g: Grid, n: usize, t: &str) -> Vec<L> {
    (wrap(t, g.inner().saturating_sub(2)).into_iter().enumerate())
        .map(|(i, l)| {
            let lead = if i == 0 { format!("{n} ") } else { "  ".into() };
            Line::from(vec![
                pad(MARGIN),
                styled(lead, Role::Strong),
                styled(l, Role::Ink),
            ])
        })
        .collect()
}

fn where_words(place: &str, host: &str) -> String {
    match place {
        "machine" => "on this machine".into(),
        "forge" => format!("on {host}"),
        _ => "in your settings".into(),
    }
}

fn plan_lines(g: Grid, p: &Plan, _h: Option<&Home>) -> Vec<L> {
    let slug_ = slug(&p.repository);
    let host_ = host(&p.repository);
    let mut b = Vec::new();
    let name = match (&p.team, p.verb.as_str()) {
        (Some((name, ..)), "join") => name.clone(),
        _ => last_part(&slug_),
    };
    let title = if p.verb == "start" {
        format!("Start the team {name}")
    } else {
        format!("Join the team {name}")
    };
    b.extend(head(g, &title));
    b.extend(text(
        g,
        "Nothing has been written yet. This is everything it does, in this order.",
        Role::Quiet,
    ));
    b.push(Line::default());
    b.extend(fact(g, "team", &p.repository));
    b.extend(fact(
        g,
        "found",
        &if p.found == "empty" {
            format!("empty; you are {} there", p.role)
        } else {
            format!("a team; you have {} access", p.role)
        },
    ));
    b.extend(fact(g, "as", &p.account));
    if !p.scope.is_empty() {
        let repos: Vec<&str> = p
            .scope
            .iter()
            .map(|x| x.trim_start_matches("repo:"))
            .collect();
        b.extend(fact(
            g,
            "linked",
            &format!(
                "{} (its sessions build work records; its issues and pull requests make the board)",
                repos.join(", ")
            ),
        ));
    }
    if let Some((_, leads, members)) = &p.team {
        b.extend(fact(g, "leads", &leads.join(", ")));
        b.extend(fact(g, "members", &members.to_string()));
        b.extend(text(g, words::UNVERIFIED, Role::Quiet));
    }
    b.push(Line::default());
    let indent = MARGIN + 3;
    for (i, st) in p.steps.iter().enumerate() {
        b.push(Line::from(vec![
            pad(MARGIN),
            styled(format!("{}", i + 1), Role::Strong),
            pad(2),
            styled(where_words(&st.place, &host_), Role::Quiet),
        ]));
        for l in wrap(&st.what, g.w.saturating_sub(indent + MARGIN)) {
            b.push(Line::from(vec![pad(indent), styled(l, Role::Ink)]));
        }
        for f in &st.files {
            for l in exact(f, g.w.saturating_sub(indent + 2 + MARGIN)) {
                b.push(Line::from(vec![pad(indent + 2), styled(l, Role::Quiet)]));
            }
        }
    }
    b.push(Line::default());
    b.extend(text(g, words::NOT_DONE, Role::Quiet));
    let bullet = theme::glyph(theme::BULLET);
    for t in &p.not_done {
        for (i, l) in wrap(t, g.inner().saturating_sub(2)).into_iter().enumerate() {
            let lead = if i == 0 { bullet } else { " " };
            b.push(Line::from(vec![
                pad(MARGIN),
                styled(lead, Role::Quiet),
                pad(1),
                styled(l, Role::Ink),
            ]));
        }
    }
    b.push(Line::default());
    b.push(Line::from(vec![
        pad(MARGIN),
        styled(words::END, Role::Quiet),
    ]));
    b
}

fn blocked_lines(g: Grid, p: &Plan, h: Option<&Home>) -> Vec<L> {
    let slug_ = slug(&p.repository);
    let (reason, why) = p.blocked.clone().unwrap_or_default();
    let mut b = Vec::new();
    if reason == "already_team" {
        let (name, leads, members) = p.team.clone().unwrap_or_default();
        b.extend(head(g, &format!("{slug_} already holds a team")));
        b.extend(text(
            g,
            &format!("The team {name} lives there, and you are not in it."),
            Role::Ink,
        ));
        b.push(Line::default());
        b.extend(fact(g, "team", &name));
        b.extend(fact(g, "leads", &leads.join(", ")));
        b.extend(fact(g, "members", &members.to_string()));
        b.extend(text(
            g,
            "named in the team's roster, not yet verified here",
            Role::Quiet,
        ));
        b.push(Line::default());
        b.extend(text(
            g,
            "To work with it, join it. To start your own, make another empty repository.",
            Role::Ink,
        ));
        return b;
    }
    let title = if p.verb == "start" {
        format!("Cannot start a team in {slug_}")
    } else {
        format!("Cannot join {slug_}")
    };
    b.extend(head(g, &title));
    b.push(Line::default());
    b.extend(row(
        g,
        Some(styled(theme::glyph(theme::FAIL), Role::Fail)),
        "refused",
        vec![styled(why, Role::Fail)],
        vec![],
    ));
    b.push(Line::default());
    if reason == "missing"
        && let Some(page) = h.and_then(|h| h.new_repository.clone())
    {
        b.extend(text(g, &format!("make it: {page}"), Role::Ink));
    }
    b.extend(text(g, "Nothing was written anywhere.", Role::Quiet));
    b
}

fn refused_lines(g: Grid, reason: &str, t: &str, last: Option<&Plan>) -> Vec<L> {
    let start = last.is_none_or(|p| p.verb == "start");
    let mut b = head(
        g,
        if start {
            "The team was not started"
        } else {
            "You did not join"
        },
    );
    b.push(Line::default());
    b.extend(row(
        g,
        Some(styled(theme::glyph(theme::FAIL), Role::Fail)),
        "refused",
        vec![styled(t.to_owned(), Role::Fail)],
        vec![],
    ));
    b.push(Line::default());
    b.extend(fact(g, "forge", "nothing was written"));
    b.extend(fact(
        g,
        "here",
        if reason == "stale_plan" {
            "nothing was written"
        } else {
            "the key and the copy stay; they are used again next time"
        },
    ));
    b.extend(fact(g, "config", "unchanged"));
    b
}

fn done_lines(g: Grid, d: &Done, h: Option<&Home>) -> Vec<L> {
    let slug_ = slug(&d.repository);
    let mut b = Vec::new();
    if d.verb == "start" {
        b.extend(head(g, &format!("Team {} started", last_part(&slug_))));
        let repos = h
            .and_then(|h| h.repository.clone())
            .unwrap_or_else(|| "this repository".into());
        b.extend(text(
            g,
            &format!(
                "You are its lead. Sessions in {repos} build work records for it; you are asked before each one is published. New chats open the team; this one goes on without it."
            ),
            Role::Ink,
        ));
    } else {
        b.extend(head(g, &format!("You joined {slug_}")));
        b.extend(text(
            g,
            "New chats open the team; this one goes on without it. You are asked before each work record is published.",
            Role::Ink,
        ));
    }
    b.push(Line::default());
    let commit: String = d.commit.chars().take(12).collect();
    b.extend(fact(
        g,
        "forge",
        &format!("commit {commit} on {}", d.branch),
    ));
    b.extend(fact(
        g,
        "config",
        &if d.config_written {
            format!("{}: this team", d.config_file)
        } else {
            "not changed: add the line of step 1 by hand".to_owned()
        },
    ));
    b.push(Line::default());
    for (i, (what, copy)) in d.next.iter().enumerate() {
        b.extend(numbered(g, i + 1, what));
        if let Some(c) = copy {
            b.extend(command(g, c));
        }
    }
    b
}

/// The key row with the lit cell (the place's one), as many lines as it needs.
pub(crate) fn key_rows(g: Grid, keys: &str) -> Vec<L> {
    (chrome::key_lines(keys, g.inner()).into_iter().enumerate())
        .map(|(i, k)| {
            let mut spans = if i == 0 {
                lead(true)
            } else {
                vec![pad(MARGIN)]
            };
            spans.push(styled(k, Role::Quiet));
            Line::from(spans)
        })
        .collect()
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn days_and_years() {
        assert_eq!(year_of(1_800_000_000), 2027);
        assert_eq!(year_of(1_798_675_200), 2026); // 2026-12-31
        assert_eq!(day("2027-01-09", 2027), "9 Jan");
        assert_eq!(day("2025-06-02", 2027), "2 Jun 2025");
        assert_eq!(day("not a day", 2027), "not a day");
        assert_eq!(slug("https://github.com/acme/x.git"), "acme/x");
        assert_eq!(host("https://localhost:3000/a/b"), "localhost:3000");
    }
}
