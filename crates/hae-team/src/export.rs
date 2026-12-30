//! `hae team export` (docs/design/V0.3.2-PART-B.md §2): the board as one HTML file for people without
//! Haecceity. The file leaves the machine, so what it may hold is chosen here, field by field: a card's
//! title, number, state, chips, labels, assignees, lane and day; the team's name and three times. Never where a
//! card came from, a session or a count of them, or who pinned or moved a card. It loads and runs nothing.

use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use hae_protocol::text::{hide_credentials, safe_url, visible};

use crate::views::{Board, BoardCard, Lane};

/// The forge was read longer ago than this: the page says so first.
const STALE_SECS: u64 = 86_400;

/// The look of the approved mock (docs/design/ui-mock-3/partb-export.js).
const CSS: &str = include_str!("export.css");

/// `hae-board-<team>-<YYYY-MM-DD>.html` (UTC). The team's name is a lead's text: no more of it than letters,
/// digits, `-` and `_` goes into a file name.
pub fn file_name(team: &str, now: u64) -> String {
    let word: String = (team.chars().take(40))
        .map(|c| match c {
            c if c.is_alphanumeric() || c == '_' => c,
            _ => '-',
        })
        .collect();
    let word = match word.trim_matches('-') {
        "" => "team",
        w => w,
    };
    format!("hae-board-{word}-{}.html", crate::day_of(now))
}

/// The page of `board`, for the team `team`, last synced at `last_sync`.
pub fn html(board: &Board, team: &str, last_sync: Option<u64>, now: u64) -> String {
    let cards = || board.lanes.iter().flat_map(|l| &l.cards);
    let written = moment(now);
    let what = match &board.repository {
        Some(r) => slug(r).to_owned(),
        None => "every repository of the team".into(),
    };
    let hosts: BTreeSet<&str> = (board.repository.as_deref().into_iter())
        .chain(cards().filter_map(|c| c.repository.as_deref()))
        .filter_map(host)
        .collect();
    let hosts = match hosts.len() {
        0 => "the forge".to_owned(),
        _ => hosts.into_iter().collect::<Vec<_>>().join(", "),
    };
    let read = match board.cached_age {
        Some(age) if age >= STALE_SECS => {
            let days = age / STALE_SECS;
            format!(
                "<p class=\"old\">This board was {days} {} old when it was saved: {} was last read on {}. Newer changes are not here.</p>",
                if days == 1 { "day" } else { "days" },
                esc(&hosts),
                moment(now.saturating_sub(age))
            )
        }
        Some(age) => format!(
            "<p>Read from {} on {}.</p>",
            esc(&hosts),
            moment(now.saturating_sub(age))
        ),
        None => "<p class=\"old\">The forge was never read for this board: its issues may be missing or old.</p>".into(),
    };
    let synced = match last_sync {
        Some(at) => format!("The team's files were last synced on {}.", moment(at)),
        None => "The team's files were never synced.".into(),
    };
    let lanes: Vec<String> = (board.lanes.iter())
        .map(|l| {
            let (key, name) = (l.lane.as_str(), lane_name(l.lane));
            let rows: Vec<String> = (l.cards.iter())
                .map(|c| card(c, board.repository.is_none()))
                .collect();
            let rows = match rows.is_empty() {
                true => "<p class=\"none\">No cards</p>".to_owned(),
                false => format!("<ul>{}</ul>", rows.join("\n")),
            };
            format!(
                "<section aria-labelledby=\"l-{key}\"><h2 id=\"l-{key}\">{name} <span>{}</span></h2>{rows}</section>",
                l.cards.len()
            )
        })
        .collect();
    let total = match cards().count() {
        1 => "1 card".to_owned(),
        n => format!("{n} cards"),
    };
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">
<meta name="referrer" content="no-referrer">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{team}: the board on {written}</title>
<style>
{CSS}</style>
</head>
<body>
<header>
<h1>{team}</h1>
<p>The board of {what} as it was on {written}. {total}.</p>
{read}
<p>{synced}</p>
</header>
<main>
{lanes}
</main>
<footer>
<p>A copy, not the live board: it does not change after it is saved.</p>
<p>Saved with Haecceity.</p>
</footer>
</body>
</html>
"#,
        team = esc(team),
        what = esc(&what),
        lanes = lanes.join("\n"),
    )
}

fn card(c: &BoardCard, everywhere: bool) -> String {
    let repo = (c.repository.as_deref())
        .filter(|_| everywhere)
        .map(slug)
        .unwrap_or_default();
    let name = match c.number {
        Some(n) => format!("{}{repo}#{n}", if c.is_pull { "PR " } else { "" }),
        None if repo.is_empty() => "team card".into(),
        None => format!("team card · {repo}"),
    };
    let closed = if c.state == "closed" {
        " · closed"
    } else {
        ""
    };
    let title = esc(&c.title);
    // Never the user info or the query of an address: a token can stand there.
    let url = c.url.as_deref().map(safe_url);
    let (title, address) = match url {
        Some(u) if own_host(&u, c.repository.as_deref()) => (
            format!(
                "<a href=\"{}\" rel=\"noopener noreferrer\">{title}</a>",
                esc(&u)
            ),
            String::new(),
        ),
        Some(u) => (title, format!("<p>{}</p>", esc(&u))),
        None => (title, String::new()),
    };
    let mut chips = Vec::new();
    if c.stalled {
        chips.push("<span class=\"warn\">stalled</span>".to_owned());
    }
    // Only that it is pinned: by whom is not for this file.
    if c.status_by.starts_with("pin:") {
        chips.push("<span>pinned</span>".into());
    }
    chips.extend((c.pull_requests.iter()).map(|n| format!("<span>PR #{n}</span>")));
    chips.extend((c.labels.iter()).map(|l| format!("<span>{}</span>", esc(l))));
    let chips = match chips.is_empty() {
        true => String::new(),
        false => format!("<p class=\"chips\">{}</p>", chips.concat()),
    };
    let mut facts = Vec::new();
    if !c.assignees.is_empty() {
        facts.push(esc(&c.assignees.join(", ")));
    }
    if let Some(at) = c.since {
        facts.push(format!(
            "in this lane since {}",
            utc(at).format("%-d %b %Y")
        ));
    }
    let facts = match facts.is_empty() {
        true => String::new(),
        false => format!("<p>{}</p>", facts.join(" · ")),
    };
    format!(
        "<li><span class=\"n\">{}{closed}</span><h3>{title}</h3>{address}{chips}{facts}</li>",
        esc(&name)
    )
}

/// A forge's, a teammate's or a lead's text, as text: what cannot be seen shown, a credential hidden, HTML's
/// own characters escaped. Every value of a board that reaches the page passes here.
fn esc(text: &str) -> String {
    let text = hide_credentials(&visible(text));
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// `url` is `https` and on the host of `repository`. A repository's id has no port, its forge may.
fn own_host(url: &str, repository: Option<&str>) -> bool {
    let (Some(host), Some(rest)) = (repository.and_then(host), url.strip_prefix("https://")) else {
        return false;
    };
    let (authority, _) = rest.split_once('/').unwrap_or((rest, ""));
    let name = match authority.split_once(':') {
        Some((name, port)) if port.parse::<u16>().is_ok() => name,
        Some(_) => return false,
        None => authority,
    };
    name.eq_ignore_ascii_case(host)
}

/// The host of `repo:<host>/<owner>/<name>`; `None` for a repository on no forge.
fn host(repository: &str) -> Option<&str> {
    let (host, _) = repository.trim_start_matches("repo:").split_once('/')?;
    (host != "local").then_some(host)
}

/// `owner/name` of `repo:<host>/owner/name`.
fn slug(repository: &str) -> &str {
    let id = repository.trim_start_matches("repo:");
    match host(repository) {
        Some(host) => &id[host.len() + 1..],
        None => id,
    }
}

fn lane_name(lane: Lane) -> &'static str {
    match lane {
        Lane::Backlog => "Backlog",
        Lane::Next => "Next",
        Lane::Doing => "Doing",
        Lane::Review => "Review",
        Lane::Done => "Done",
    }
}

fn utc(at: u64) -> DateTime<Utc> {
    DateTime::from_timestamp(i64::try_from(at).unwrap_or(0), 0).unwrap_or_default()
}

/// UTC, said so: the reader is somewhere else.
fn moment(at: u64) -> String {
    utc(at).format("%-d %B %Y, %H:%M UTC").to_string()
}
