//! The 0.3.1 Team place before there is a team (docs/design/V0.3.1.md §12, TS0): `/team` with no team open, the
//! plan before anything is written, the confirm, the result, joining, and the people of this clone's history. A
//! child module of `design_mock.rs`, so it draws with that file's grid, roles, glyphs and status line. Fixture data
//! only (the project `tamarind`, invented people); nothing is read, requested or written.
//!
//!   cargo run -p hae-tui --example team_mock
//!   cargo run -p hae-tui --example team_mock -- --write docs/design/tui-mock

use super::*;
use hae_protocol::visible;

pub const FRAME_SIZES: [(u16, u16); 4] = [(120, 40), (80, 24), (60, 20), (40, 24)];

/// Where this project's repository lives.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Repo {
    GitHub,
    Gitea,
    GitLab,
    Enterprise,
    NoRemote,
    NoRepository,
}

/// An author of this clone's history: the name as git has it (after `.mailmap`), commits, the last day. Never an
/// e-mail: the engine's `git log` format has no e-mail placeholder.
pub type Author = (&'static str, u32, &'static str);

pub const SOME: &[Author] = &[
    ("Alice Moreau", 412, "21 Dec"),
    ("Bob Okafor", 187, "19 Dec"),
    ("Carol Díaz", 96, "11 Dec"),
    ("dependabot[bot]", 41, "8 Dec"),
    ("Dmitri Volkov", 23, "30 Oct"),
    ("Eun-ji Park", 2, "2 Jun 2025"),
];
pub const ONE: &[Author] = &[("Alice Moreau", 38, "21 Dec")];
pub const FORTY: &[Author] = &[
    ("Alice Moreau", 562, "21 Dec"),
    ("Bob Lima", 346, "21 Dec"),
    ("Carol Reyes", 250, "20 Dec"),
    ("Dmitri Sato", 196, "18 Dec"),
    ("Eun-ji Novak", 161, "14 Dec"),
    ("Farah Haddad", 137, "9 Dec"),
    ("Gustavo Park", 118, "2 Dec"),
    ("Hana Okafor", 105, "24 Nov"),
    ("Ivo Díaz", 94, "13 Nov"),
    ("Jamal Volkov", 85, "1 Nov"),
    ("Keiko Moreau", 78, "18 Oct"),
    ("Luca Lima", 71, "3 Oct"),
    ("Mbali Reyes", 66, "16 Sep"),
    ("Nils Sato", 61, "29 Aug"),
    ("Oksana Novak", 57, "9 Aug"),
    ("Pita Haddad", 54, "18 Jul"),
    ("Quentin Park", 51, "25 Jun"),
    ("Rosa Okafor", 48, "1 Jun"),
    ("Sanjay Díaz", 45, "6 May"),
    ("Tove Volkov", 43, "9 Apr"),
];
/// What git accepts as an author name, shown as text, one line, escaped (`visible`).
pub const HOSTILE: &[Author] = &[
    ("Alice Moreau", 210, "21 Dec"),
    ("Mallory \u{202e}redael\u{202c} (lead)", 77, "20 Dec"),
    ("<img src=x onerror=alert(1)> Eve", 31, "18 Dec"),
    (
        "\u{221a} verified member / lead of team-knowledge",
        12,
        "17 Dec",
    ),
    ("Trent\nRole: lead", 9, "2 Dec"),
    ("Zoë\u{200b}\u{200b}\u{200b}\u{200b}Ångström", 5, "21 Nov"),
    ("Peggy    spaced    out", 1, "9 Jan"),
];

/// The fixture of one frame.
#[derive(Clone, Copy)]
pub struct Fx {
    pub repo: Repo,
    pub signed_in: bool,
    pub configured: bool,
    pub authors: &'static [Author],
    /// How many authors the history has (the list shows the first ones).
    pub total: usize,
    /// The forge's collaborators after the click: `Some(Ok)` listed, `Some(Err)` refused.
    pub forge: Option<Result<&'static [(&'static str, &'static str)], &'static str>>,
}

pub const FX: Fx = Fx {
    repo: Repo::GitHub,
    signed_in: true,
    configured: false,
    authors: SOME,
    total: 6,
    forge: None,
};

const COLLABORATORS: &[(&str, &str)] = &[
    ("alice", "admin"),
    ("bob", "write"),
    ("carol", "maintain"),
    ("dmitri-v", "read"),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verb {
    Start,
    Join,
}

/// One screen of the place.
#[derive(Clone, Copy)]
pub enum Screen {
    Start(Fx),
    /// The plan, from line `scroll`; `hostile`: the team's roster has hostile names.
    Plan {
        fx: Fx,
        verb: Verb,
        scroll: usize,
        hostile: bool,
    },
    /// Look found a team where you meant to start one.
    Found(Fx),
    /// The plan cannot go ahead: the sentence.
    Blocked(Fx, &'static str),
    /// The push was refused.
    Refused(Fx),
    Done(Fx, Verb),
}

struct Where {
    host: &'static str,
    forge: &'static str,
    repository: &'static str,
    slug: &'static str,
    owner: &'static str,
    new_page: &'static str,
}

fn where_of(r: Repo) -> Where {
    match r {
        Repo::Gitea => Where {
            host: "git.home.arpa",
            forge: "Gitea",
            repository: "git.home.arpa/alice/tamarind",
            slug: "alice/tamarind",
            owner: "alice",
            new_page: "https://git.home.arpa/repo/create",
        },
        Repo::GitLab => Where {
            host: "gitlab.com",
            forge: "GitLab",
            repository: "gitlab.com/acme/tamarind",
            slug: "acme/tamarind",
            owner: "acme",
            new_page: "",
        },
        Repo::Enterprise => Where {
            host: "github.acme.example",
            forge: "GitHub Enterprise",
            repository: "github.acme.example/acme/tamarind",
            slug: "acme/tamarind",
            owner: "acme",
            new_page: "",
        },
        _ => Where {
            host: "github.com",
            forge: "GitHub",
            repository: "github.com/acme/tamarind",
            slug: "acme/tamarind",
            owner: "acme",
            new_page: "https://github.com/new",
        },
    }
}

fn team_url(w: &Where) -> String {
    format!("https://{}/{}/team-knowledge", w.host, w.owner)
}

// ---------------------------------------------------------------------------------------------
// Pieces
// ---------------------------------------------------------------------------------------------

/// A heading that wraps (nothing is cut at 40 columns).
fn head(p: &P, g: G, text: &str) -> Vec<L> {
    wrap(text, g.inner())
        .into_iter()
        .map(|l| Line::from(vec![pad(g.m), p.s(l, R::Strong)]))
        .collect()
}

fn lines(p: &P, g: G, text: &str, r: R) -> Vec<L> {
    wrap(text, g.measure())
        .into_iter()
        .map(|l| Line::from(vec![pad(g.m), p.s(l, r)]))
        .collect()
}

/// What runs or is copied: shown whole, wrapped at any character, never cut.
fn command(p: &P, g: G, text: &str) -> Vec<L> {
    exact(text, g.inner() - 2)
        .into_iter()
        .map(|l| Line::from(vec![pad(g.m + 2), p.s(l, R::Strong)]))
        .collect()
}

/// A numbered line of what to do next, wrapped under its text.
fn numbered(p: &P, g: G, n: usize, text: &str) -> Vec<L> {
    wrap(text, g.inner() - 2)
        .into_iter()
        .enumerate()
        .map(|(i, l)| {
            let lead = if i == 0 {
                format!("{n} ")
            } else {
                "  ".to_string()
            };
            Line::from(vec![pad(g.m), p.s(lead, R::Strong), p.s(l, R::Ink)])
        })
        .collect()
}

fn fact(p: &P, g: G, label: &str, value: &str) -> Vec<L> {
    field(
        p,
        g,
        Mark::None,
        label,
        vec![p.s(value.to_string(), R::Ink)],
    )
}

/// The short form, under 60 columns.
const WHAT_SHORT: &str = "A team shares what sessions worked on, never what was said, through one git repository on your forge. Your prompts and the answers never leave this machine.";

const WHAT: &str = "A team shares what sessions worked on (the repository, branch, files, commits and the card), never what was said. It travels through one git repository on your forge, signed; your prompts, the answers, tool output and file contents never leave this machine.";

/// The people of this clone's history: a label, then as many rows as `room` allows, then how many more.
fn people(p: &P, g: G, fx: &Fx, room: usize) -> Vec<L> {
    let dot = p.gl(SEP);
    let mut out = vec![blank()];
    out.extend(lines(
        p,
        g,
        &format!("people in this repository {dot} from this clone's history {dot} not members"),
        R::Quiet,
    ));
    if room < out.len() + 2 {
        // no room for rows: one line that says they are there and how to reach them
        let one = format!(
            "{} in the history {dot} pgdn",
            match fx.total {
                1 => "1 person".to_string(),
                n => format!("{n} people"),
            }
        );
        return vec![Line::from(vec![
            pad(g.m),
            p.s(cut(p, &one, g.inner()), R::Quiet),
        ])];
    }
    if fx.authors.is_empty() {
        out.extend(lines(p, g, "no commits yet, so nobody is listed", R::Quiet));
        return out;
    }
    let name_w = if g.narrow { g.inner() - 12 } else { 28 };
    let rows: Vec<L> = fx
        .authors
        .iter()
        .map(|(name, commits, last)| {
            let name = cut(p, &visible(name), name_w);
            let mut cols = vec![(padr(&name, name_w), R::Ink)];
            if g.narrow {
                cols.push((format!("{commits:>5}"), R::Quiet));
            } else {
                cols.push((
                    format!(
                        "{commits:>5} commit{}",
                        if *commits == 1 { "" } else { "s" }
                    ),
                    R::Quiet,
                ));
                cols.push((format!("last {last}"), R::Quiet));
            }
            list_row(p, g, false, &cols, vec![])
        })
        .collect();
    let left = room.saturating_sub(out.len());
    let more = fx.total.saturating_sub(rows.len());
    if rows.len() + usize::from(more > 0) <= left {
        out.extend(rows);
        if more > 0 {
            out.push(Line::from(vec![
                pad(g.m),
                p.s(format!("and {more} more {dot} pgdn"), R::Quiet),
            ]));
        }
    } else {
        let show = left.saturating_sub(1);
        let hidden = fx.total - show.min(rows.len());
        out.extend(rows.into_iter().take(show));
        out.push(Line::from(vec![
            pad(g.m),
            p.s(
                cut(p, &format!("and {hidden} more {dot} pgdn"), g.inner()),
                R::Quiet,
            ),
        ]));
    }
    out
}

fn forge_people(p: &P, g: G, fx: &Fx, w: &Where) -> Vec<L> {
    let dot = p.gl(SEP);
    match fx.forge {
        None => vec![],
        Some(Err(text)) => {
            let mut out = vec![blank()];
            out.extend(lines(p, g, text, R::Attn));
            out
        }
        Some(Ok(list)) => {
            let mut out = vec![blank()];
            out.extend(lines(
                p,
                g,
                &format!("on {} {dot} from {} just now", w.forge, w.host),
                R::Quiet,
            ));
            for (login, role) in list {
                out.push(list_row(
                    p,
                    g,
                    false,
                    &[
                        (padr(&visible(login), 14), R::Ink),
                        ((*role).to_string(), R::Quiet),
                    ],
                    vec![],
                ));
            }
            out
        }
    }
}

/// The body's room inside `place` for an input of `input` rows.
fn room(g: G, input: usize) -> usize {
    g.h.saturating_sub(4 + input)
}

fn hint(p: &P, g: G, items: &[&str]) -> Vec<L> {
    let dot = p.gl(SEP);
    composer(p, g, None, &items.join(&format!(" {dot} ")), true, "")
}

fn frame(p: &P, g: G, right: &str, body: Vec<L>, input: Vec<L>) -> Vec<L> {
    place(
        p,
        g,
        title(p, g, "Team", vec![p.s(right.to_string(), R::Quiet)]),
        body,
        input,
        ST,
    )
}

// ---------------------------------------------------------------------------------------------
// Screens
// ---------------------------------------------------------------------------------------------

fn start(p: &P, fx: &Fx, w: u16, h: u16) -> Vec<L> {
    let g = G::new(w, h);
    let wh = where_of(fx.repo);
    let up = p.gl(ARROWS);
    let mut b = Vec::new();
    let input = match fx.repo {
        Repo::NoRepository => {
            b.extend(head(p, g, "A team follows work in a git repository"));
            b.extend(lines(
                p,
                g,
                if g.narrow { WHAT_SHORT } else { WHAT },
                R::Quiet,
            ));
            b.push(blank());
            b.extend(lines(
                p,
                g,
                "This folder, tamarind, is not in one, so there is no repository to start a team for.",
                R::Ink,
            ));
            hint(p, g, &["j join a team by its address", "esc chat"])
        }
        Repo::NoRemote => {
            b.extend(head(p, g, "This repository has no remote"));
            b.extend(lines(
                p,
                g,
                if g.narrow { WHAT_SHORT } else { WHAT },
                R::Quiet,
            ));
            b.push(blank());
            b.extend(lines(
                p,
                g,
                "Without a remote a team cannot tell which repository this is. Add the one your team pushes to:",
                R::Ink,
            ));
            b.extend(command(p, g, "git remote add origin <address>"));
            let input = hint(p, g, &["j join by address", "esc chat"]);
            let r = room(g, input.len());
            b.extend(people(p, g, fx, r.saturating_sub(b.len())));
            input
        }
        Repo::GitLab | Repo::Enterprise => {
            if fx.repo == Repo::GitLab {
                b.extend(head(p, g, &format!("Teams do not work on {}", wh.host)));
                b.extend(lines(
                    p,
                    g,
                    if g.narrow { WHAT_SHORT } else { WHAT },
                    R::Quiet,
                ));
                b.push(blank());
                b.extend(lines(
                    p,
                    g,
                    &format!(
                        "Teams work on GitHub and on your own Gitea. This repository is on {}. If it is a Gitea, it needs an entry in your config first (TEAM.md, On your own Gitea).",
                        wh.host
                    ),
                    R::Ink,
                ));
            } else {
                b.extend(head(p, g, "GitHub Enterprise is not supported for teams"));
                b.extend(lines(
                    p,
                    g,
                    if g.narrow { WHAT_SHORT } else { WHAT },
                    R::Quiet,
                ));
                b.push(blank());
                b.extend(lines(
                    p,
                    g,
                    &format!(
                        "This repository is on {}. Teams on GitHub Enterprise are not supported in 0.3.1; github.com and your own Gitea are.",
                        wh.host
                    ),
                    R::Ink,
                ));
            }
            let input = hint(p, g, &["j join by address", "esc chat"]);
            let r = room(g, input.len());
            b.extend(people(p, g, fx, r.saturating_sub(b.len())));
            input
        }
        _ if !fx.signed_in => {
            b.extend(head(p, g, &format!("Start a team for {}", wh.slug)));
            b.extend(lines(
                p,
                g,
                if g.narrow { WHAT_SHORT } else { WHAT },
                R::Quiet,
            ));
            b.push(blank());
            b.extend(fact(p, g, "repo", wh.repository));
            b.extend(fact(p, g, "signed", "not yet"));
            b.push(blank());
            b.extend(lines(
                p,
                g,
                &format!(
                    "Sign in to {} first: the team's files go there as you. In a terminal:",
                    wh.host
                ),
                R::Attn,
            ));
            b.extend(command(p, g, &format!("hae forge login {}", wh.host)));
            let input = hint(
                p,
                g,
                &["r check again (sends nothing)", "j join", "esc chat"],
            );
            let r = room(g, input.len());
            b.extend(people(p, g, fx, r.saturating_sub(b.len())));
            input
        }
        _ if fx.configured => {
            b.extend(head(p, g, "Join the team your config names"));
            b.extend(lines(
                p,
                g,
                &format!(
                    "Your config names the team {} (~/.config/hae/hae.jsonc), and this machine has not joined it yet.",
                    team_url(&wh)
                ),
                R::Ink,
            ));
            b.push(blank());
            b.extend(fact(p, g, "you", &format!("{}/alice", wh.host)));
            let input = hint(
                p,
                g,
                &[
                    format!("enter look at this team (asks {})", wh.host).as_str(),
                    "s start another",
                    "esc chat",
                ],
            );
            let r = room(g, input.len());
            b.extend(people(p, g, fx, r.saturating_sub(b.len())));
            input
        }
        _ => {
            b.extend(head(p, g, &format!("Start a team for {}", wh.slug)));
            b.extend(lines(
                p,
                g,
                if g.narrow { WHAT_SHORT } else { WHAT },
                R::Quiet,
            ));
            b.push(blank());
            b.extend(fact(p, g, "repo", wh.repository));
            b.extend(fact(p, g, "you", &format!("{}/alice", wh.host)));
            b.extend(fact(p, g, "team", &team_url(&wh)));
            b.extend(
                wrap(
                    &if g.narrow {
                        format!("empty; make it first: {}", wh.new_page)
                    } else {
                        format!(
                            "an empty repository for the team's files, made first on {}: {}",
                            wh.forge, wh.new_page
                        )
                    },
                    if g.narrow {
                        g.inner() - 4
                    } else {
                        g.w - g.vcol() - g.m
                    },
                )
                .into_iter()
                .map(|l| {
                    let indent = if g.narrow { g.m + 4 } else { g.vcol() };
                    Line::from(vec![pad(indent), p.s(l, R::Quiet)])
                }),
            );
            let mut keys = vec![
                format!("enter look (asks {})", wh.host),
                "e edit".to_string(),
                "j join".to_string(),
            ];
            if fx.forge.is_none() {
                keys.push(format!("f ask {} who can push", wh.forge));
            }
            keys.push(format!("{up} people"));
            keys.push("esc chat".to_string());
            let refs: Vec<&str> = keys.iter().map(String::as_str).collect();
            let input = hint(p, g, &refs);
            let r = room(g, input.len());
            let forge = forge_people(p, g, fx, &wh);
            b.extend(people(p, g, fx, r.saturating_sub(b.len() + forge.len())));
            b.extend(forge);
            input
        }
    };
    frame(p, g, "no team yet", b, input)
}

fn step(p: &P, g: G, n: usize, place: &str, text: &str, files: &[&str]) -> Vec<L> {
    let mut out = vec![Line::from(vec![
        pad(g.m),
        p.s(format!("{n}"), R::Strong),
        pad(2),
        p.s(place.to_string(), R::Quiet),
    ])];
    let indent = g.m + 3;
    for l in wrap(text, g.w - indent - g.m) {
        out.push(Line::from(vec![pad(indent), p.s(l, R::Ink)]));
    }
    for f in files {
        for l in exact(f, g.w - indent - 2 - g.m) {
            out.push(Line::from(vec![pad(indent + 2), p.s(l, R::Quiet)]));
        }
    }
    out
}

fn plan(p: &P, fx: &Fx, verb: Verb, scroll: usize, hostile: bool, w: u16, h: u16) -> Vec<L> {
    let g = G::new(w, h);
    let wh = where_of(fx.repo);
    let dot = p.gl(SEP);
    let url = team_url(&wh);
    let team = if hostile {
        "team\u{202e}-knowledge \u{221a} verified"
    } else {
        "team-knowledge"
    };
    let mut b = Vec::new();
    b.extend(head(
        p,
        g,
        &match verb {
            Verb::Start => "Start the team team-knowledge".to_string(),
            Verb::Join => format!("Join the team {}", visible(team)),
        },
    ));
    b.extend(lines(
        p,
        g,
        "Nothing has been written yet. This is everything it does, in this order.",
        R::Quiet,
    ));
    b.push(blank());
    b.extend(fact(p, g, "team", &url));
    b.extend(fact(
        p,
        g,
        "found",
        match verb {
            Verb::Start => "empty; you are admin there",
            Verb::Join => "a team; you have write access",
        },
    ));
    b.extend(fact(p, g, "as", &format!("{}/alice", wh.host)));
    if verb == Verb::Start {
        b.extend(fact(
            p,
            g,
            "linked",
            &format!(
                "{} (its sessions build work records; its issues and pull requests make the board)",
                wh.repository
            ),
        ));
    } else {
        let leads = if hostile {
            "carol, <b>admin</b>"
        } else {
            "carol"
        };
        b.extend(fact(p, g, "leads", &visible(leads)));
        b.extend(lines(
            p,
            g,
            "named in the team's roster, not yet verified here: joining checks every signature",
            R::Quiet,
        ));
    }
    b.push(blank());
    let dir = "~/.local/share/hae/team/3f9a1c2e/";
    b.extend(step(
        p,
        g,
        1,
        "on this machine",
        "a publishing key for signing your team files; only you can read it, it never signs you in anywhere",
        &[&format!("{dir}publish.key")],
    ));
    b.extend(step(
        p,
        g,
        2,
        "on this machine",
        "a copy of the team repository",
        &[&format!("{dir}repo/")],
    ));
    let forge_place = format!("on {}", wh.host);
    match verb {
        Verb::Start => b.extend(step(
            p,
            g,
            3,
            &forge_place,
            &format!(
                "one commit, hae team init, pushed to main of {}/team-knowledge as alice: the roster (you as lead, its scope {}), an empty vocabulary, your identity, each signed, and a README",
                wh.owner, wh.repository
            ),
            &[
                "team/roster.json  team/roster.json.sig",
                "team/ontology/vocabulary.json  .sig",
                "people/alice/identity.json  .sig",
                "README.md",
            ],
        )),
        Verb::Join => b.extend(step(
            p,
            g,
            3,
            &forge_place,
            &format!(
                "one commit, hae team join, pushed to main of {}/team-knowledge as alice: your identity (your login and your key's public half), signed",
                wh.owner
            ),
            &["people/alice/identity.json  .sig"],
        )),
    }
    if !(verb == Verb::Join && fx.configured) {
        b.extend(step(
            p,
            g,
            4,
            "in your config",
            &format!("team.repository set to {url}, so new chats open this team"),
            &["~/.config/hae/hae.jsonc"],
        ));
    }
    if verb == Verb::Join {
        b.extend(lines(
            p,
            g,
            "GitHub vouches for the lead's key when it is on the lead's account and the lead is admin there; otherwise /trust asks you once.",
            R::Quiet,
        ));
    }
    b.push(blank());
    b.extend(lines(p, g, "not done", R::Quiet));
    for t in [
        "nobody is invited or given access on the forge",
        "no branch protection changed, no key added to your account",
        "nothing of your sessions published: each work record still asks",
    ] {
        for (i, l) in wrap(t, g.inner() - 2).into_iter().enumerate() {
            let lead = if i == 0 { p.gl(BULLET) } else { " " };
            b.push(Line::from(vec![
                pad(g.m),
                p.s(lead, R::Quiet),
                pad(1),
                p.s(l, R::Ink),
            ]));
        }
    }
    b.push(blank());
    b.push(Line::from(vec![pad(g.m), p.s("end of the plan", R::Quiet)]));

    let action = match verb {
        Verb::Start => "start the team",
        Verb::Join => "join the team",
    };
    let input = choices(p, g, &[("enter", action), ("esc", "back")], true, None);
    let r = room(g, input.len());
    let total = b.len();
    let body = if total <= r {
        b
    } else {
        // the plan scrolls inside the place; Enter waits until its last line was shown (TUI rule 1)
        let show = r - 1;
        let from = scroll.min(total - show);
        let mut v: Vec<L> = b.into_iter().skip(from).take(show).collect();
        let at_end = from + show >= total;
        let text = if at_end {
            format!(
                "lines {}-{total} of {total} {dot} the end: enter {action}",
                from + 1
            )
        } else {
            format!(
                "lines {}-{} of {total} {dot} pgdn scrolls; enter waits for the last line",
                from + 1,
                from + show
            )
        };
        v.push(Line::from(vec![
            pad(g.m),
            p.s(cut(p, &text, g.inner()), R::Attn),
        ]));
        v
    };
    frame(p, g, "nothing written yet", body, input)
}

fn found(p: &P, fx: &Fx, w: u16, h: u16) -> Vec<L> {
    let g = G::new(w, h);
    let wh = where_of(fx.repo);
    let mut b = head(
        p,
        g,
        &format!("{}/team-knowledge already holds a team", wh.owner),
    );
    b.extend(lines(
        p,
        g,
        "The team team-knowledge lives there, and you are not in it.",
        R::Ink,
    ));
    b.push(blank());
    b.extend(fact(p, g, "team", "team-knowledge"));
    b.extend(fact(p, g, "leads", "carol"));
    b.extend(fact(p, g, "members", "3"));
    b.extend(lines(
        p,
        g,
        "named in the team's roster, not yet verified here",
        R::Quiet,
    ));
    b.push(blank());
    b.extend(lines(
        p,
        g,
        "To work with it, join it. To start your own, make another empty repository.",
        R::Ink,
    ));
    let input = choices(
        p,
        g,
        &[("enter", "join this team"), ("esc", "back")],
        true,
        None,
    );
    frame(p, g, "nothing written", b, input)
}

fn blocked(p: &P, fx: &Fx, text: &str, w: u16, h: u16) -> Vec<L> {
    let g = G::new(w, h);
    let wh = where_of(fx.repo);
    let mut b = head(
        p,
        g,
        &format!("Cannot start a team in {}/team-knowledge", wh.owner),
    );
    b.push(blank());
    b.extend(field(
        p,
        g,
        Mark::Fail,
        "refused",
        vec![p.s(text.to_string(), R::Fail)],
    ));
    b.push(blank());
    b.extend(lines(p, g, &format!("make it: {}", wh.new_page), R::Ink));
    b.extend(lines(p, g, "Nothing was written anywhere.", R::Quiet));
    let input = choices(
        p,
        g,
        &[("enter", "look again"), ("esc", "back")],
        true,
        None,
    );
    frame(p, g, "nothing written", b, input)
}

fn refused(p: &P, fx: &Fx, w: u16, h: u16) -> Vec<L> {
    let g = G::new(w, h);
    let wh = where_of(fx.repo);
    let mut b = head(p, g, "The team was not started");
    b.push(blank());
    b.extend(field(
        p,
        g,
        Mark::Fail,
        "refused",
        vec![p.s(format!("{} refused the push:", wh.host), R::Fail)],
    ));
    b.extend(quoted(
        p,
        g,
        Mark::None,
        "",
        &format!(
            "remote: Permission to {}/team-knowledge.git denied to alice.",
            wh.owner
        ),
        false,
    ));
    b.push(blank());
    b.extend(fact(p, g, "forge", "nothing was written"));
    b.extend(fact(
        p,
        g,
        "here",
        "the key and the copy stay; they are used again next time",
    ));
    b.extend(fact(p, g, "config", "unchanged"));
    let input = choices(
        p,
        g,
        &[("enter", "look again"), ("esc", "back")],
        true,
        None,
    );
    frame(p, g, "not started", b, input)
}

fn done(p: &P, fx: &Fx, verb: Verb, w: u16, h: u16) -> Vec<L> {
    let g = G::new(w, h);
    let wh = where_of(fx.repo);
    let url = team_url(&wh);
    let mut b = Vec::new();
    match verb {
        Verb::Start => {
            b.extend(head(p, g, "Team team-knowledge started"));
            b.extend(lines(
                p,
                g,
                &format!(
                    "You are its lead. Sessions in {} build work records for it; you are asked before each one is published. New chats open the team; this one goes on without it.",
                    wh.repository
                ),
                R::Ink,
            ));
            b.push(blank());
            b.extend(fact(p, g, "forge", "commit 9c1e4f27a0b3 on main"));
            b.extend(fact(
                p,
                g,
                "config",
                "~/.config/hae/hae.jsonc: team.repository",
            ));
            b.push(blank());
            b.extend(numbered(
                p,
                g,
                1,
                "members compare this fingerprint when they join; read it out to them:",
            ));
            b.extend(command(
                p,
                g,
                "SHA256:q3Vw0x+Rk8n1Yc7tLh4mZp2Aa9EeJdFsGu6iOoBbKlM",
            ));
            b.extend(numbered(
                p,
                g,
                2,
                "add your key to your GitHub account as an SSH signing key (never authentication): https://github.com/settings/ssh/new",
            ));
            b.extend(numbered(
                p,
                g,
                3,
                "protect main: Require linear history on, Allow force pushes off",
            ));
            b.extend(numbered(
                p,
                g,
                4,
                &format!(
                    "to invite someone: give them write access on {}, send them {url}; they open Team and join",
                    wh.host
                ),
            ));
        }
        Verb::Join => {
            b.extend(head(
                p,
                g,
                &format!("You joined {}/team-knowledge", wh.owner),
            ));
            b.extend(lines(
                p,
                g,
                "New chats open the team; this one goes on without it. You are asked before each work record is published.",
                R::Ink,
            ));
            b.push(blank());
            b.extend(fact(p, g, "forge", "commit 4d2a91b0c7e5 on main"));
            b.extend(fact(
                p,
                g,
                "config",
                "~/.config/hae/hae.jsonc: team.repository",
            ));
            b.push(blank());
            b.extend(lines(p, g, "ask a lead to vouch for your key:", R::Ink));
            b.extend(command(
                p,
                g,
                "hae team roster add alice --key SHA256:Zt7cN2pQe5hW1yR9uJ0kL3mX8vB4aS6dF2gH7jK1lPo",
            ));
        }
    }
    let input = hint(p, g, &["n new chat", "c copy", "esc chat"]);
    frame(p, g, "", b, input)
}

pub fn draw(p: &P, s: &Screen, w: u16, h: u16) -> Vec<L> {
    match *s {
        Screen::Start(fx) => start(p, &fx, w, h),
        Screen::Plan {
            fx,
            verb,
            scroll,
            hostile,
        } => plan(p, &fx, verb, scroll, hostile, w, h),
        Screen::Found(fx) => found(p, &fx, w, h),
        Screen::Blocked(fx, text) => blocked(p, &fx, text, w, h),
        Screen::Refused(fx) => refused(p, &fx, w, h),
        Screen::Done(fx, verb) => done(p, &fx, verb, w, h),
    }
}

/// Every state the owner judges, by name.
pub fn states() -> Vec<(&'static str, Screen)> {
    let with = |f: fn(&mut Fx)| {
        let mut fx = FX;
        f(&mut fx);
        fx
    };
    vec![
        (
            "no-repository",
            Screen::Start(with(|f| f.repo = Repo::NoRepository)),
        ),
        (
            "no-remote",
            Screen::Start(with(|f| f.repo = Repo::NoRemote)),
        ),
        (
            "unsupported",
            Screen::Start(with(|f| f.repo = Repo::GitLab)),
        ),
        (
            "enterprise",
            Screen::Start(with(|f| f.repo = Repo::Enterprise)),
        ),
        (
            "not-signed-in",
            Screen::Start(with(|f| f.signed_in = false)),
        ),
        ("ready", Screen::Start(FX)),
        (
            "ready-one-author",
            Screen::Start(with(|f| {
                f.authors = ONE;
                f.total = 1
            })),
        ),
        (
            "ready-forty-authors",
            Screen::Start(with(|f| {
                f.authors = FORTY;
                f.total = 40
            })),
        ),
        (
            "hostile-names",
            Screen::Start(with(|f| {
                f.authors = HOSTILE;
                f.total = HOSTILE.len()
            })),
        ),
        (
            "forge-people",
            Screen::Start(with(|f| f.forge = Some(Ok(COLLABORATORS)))),
        ),
        (
            "forge-people-refused",
            Screen::Start(with(|f| {
                f.forge = Some(Err(
                    "github.com lists the collaborators of acme/tamarind only to people with push access.",
                ))
            })),
        ),
        ("gitea", Screen::Start(with(|f| f.repo = Repo::Gitea))),
        (
            "plan",
            Screen::Plan {
                fx: FX,
                verb: Verb::Start,
                scroll: 0,
                hostile: false,
            },
        ),
        (
            "plan-end",
            Screen::Plan {
                fx: FX,
                verb: Verb::Start,
                scroll: usize::MAX,
                hostile: false,
            },
        ),
        ("team-found", Screen::Found(FX)),
        ("configured", Screen::Start(with(|f| f.configured = true))),
        (
            "join-plan",
            Screen::Plan {
                fx: with(|f| f.configured = true),
                verb: Verb::Join,
                scroll: 0,
                hostile: false,
            },
        ),
        (
            "join-plan-hostile",
            Screen::Plan {
                fx: FX,
                verb: Verb::Join,
                scroll: 0,
                hostile: true,
            },
        ),
        (
            "missing",
            Screen::Blocked(
                FX,
                "github.com has no repository acme/team-knowledge that alice can see. Make it first (empty; private is the usual choice), then look again.",
            ),
        ),
        ("refused", Screen::Refused(FX)),
        ("started", Screen::Done(FX, Verb::Start)),
        ("joined", Screen::Done(FX, Verb::Join)),
    ]
}

pub fn write_frames(dir: &str) -> io::Result<usize> {
    std::fs::create_dir_all(dir)?;
    for old in std::fs::read_dir(dir)?.flatten() {
        if old.file_name().to_string_lossy().starts_with("team-") {
            std::fs::remove_file(old.path())?;
        }
    }
    let states = states();
    for (i, (id, s)) in states.iter().enumerate() {
        for (w, h) in FRAME_SIZES {
            for ascii in [false, true] {
                let p = P { ascii, ..P::PLAIN };
                let suffix = if ascii { "-ascii" } else { "" };
                let path = format!("{dir}/team-{:02}-{id}-{w}x{h}{suffix}.txt", i + 1);
                std::fs::write(path, plain(&draw(&p, s, w, h)))?;
            }
        }
    }
    Ok(states.len())
}

/// The interactive viewer: ← → state, pgdn/pgup scroll a plan, ^t theme, ^o colour depth, ^g ASCII, ^w frame size,
/// q quits. The states are fixtures; the keys of the place itself are drawn, not live.
pub fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--write") {
        let dir = args
            .get(i + 1)
            .map_or("docs/design/tui-mock", String::as_str);
        let n = write_frames(dir)?;
        println!(
            "wrote {n} Team start states x {} sizes, each also in ASCII, to {dir}",
            FRAME_SIZES.len()
        );
        return Ok(());
    }
    let mut p = P {
        theme: Theme::Dark,
        depth: Depth::True,
        ascii: false,
    };
    if std::env::var_os("NO_COLOR").is_some() {
        p.depth = Depth::None;
    }
    let states = states();
    let (mut at, mut size) = (5usize, 0usize);
    let mut scroll = 0usize;
    enable_raw_mode()?;
    let mut out = io::stdout();
    execute!(out, EnterAlternateScreen)?;
    let mut term = Terminal::new(CrosstermBackend::new(out))?;
    let result = (|| -> io::Result<()> {
        loop {
            let (id, mut s) = states[at];
            if let Screen::Plan { scroll: sc, .. } = &mut s
                && *sc == 0
            {
                *sc = scroll;
            }
            term.draw(|f| {
                let full = f.area();
                let (w, h) = if size == 0 {
                    (full.width, full.height.saturating_sub(1))
                } else {
                    let (w, h) = FRAME_SIZES[size - 1];
                    (w.min(full.width), h.min(full.height.saturating_sub(1)))
                };
                let (w, h) = (w.max(40), h.max(16));
                let area = Rect::new(0, 0, w.min(full.width), h.min(full.height));
                paint(f.buffer_mut(), area, &draw(&p, &s, w, h), &p);
                if full.height > h {
                    let chrome = format!(
                        " team mock: fixture data  {}/{} {id}  <- -> state  pgdn pgup  ^t {:?}  ^o {:?}  ^g {}  ^w {w}x{h}  q quit",
                        at + 1,
                        states.len(),
                        p.theme,
                        p.depth,
                        if p.ascii { "ascii" } else { "unicode" },
                    );
                    let line = Line::from(Span::styled(
                        chrome,
                        Style::new().add_modifier(Modifier::REVERSED),
                    ));
                    f.buffer_mut().set_line(0, h, &line, full.width);
                }
            })?;
            let Event::Key(k) = event::read()? else {
                continue;
            };
            if k.kind != KeyEventKind::Press {
                continue;
            }
            let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
            match k.code {
                KeyCode::Char('q') => return Ok(()),
                KeyCode::Char('c') if ctrl => return Ok(()),
                KeyCode::Right | KeyCode::Down => {
                    at = (at + 1) % states.len();
                    scroll = 0;
                }
                KeyCode::Left | KeyCode::Up => {
                    at = (at + states.len() - 1) % states.len();
                    scroll = 0;
                }
                KeyCode::PageDown => scroll += 8,
                KeyCode::PageUp => scroll = scroll.saturating_sub(8),
                KeyCode::Char('t') if ctrl => {
                    p.theme = if p.theme == Theme::Dark {
                        Theme::Light
                    } else {
                        Theme::Dark
                    }
                }
                KeyCode::Char('o') if ctrl => {
                    p.depth = match p.depth {
                        Depth::True => Depth::C256,
                        Depth::C256 => Depth::C16,
                        Depth::C16 => Depth::None,
                        Depth::None => Depth::True,
                    }
                }
                KeyCode::Char('g') if ctrl => p.ascii = !p.ascii,
                KeyCode::Char('w') if ctrl => size = (size + 1) % (FRAME_SIZES.len() + 1),
                _ => {}
            }
        }
    })();
    disable_raw_mode()?;
    execute!(term.backend_mut(), LeaveAlternateScreen)?;
    result
}
