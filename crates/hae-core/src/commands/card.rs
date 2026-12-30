//! `/card`: this session's card (docs/design/KNOWLEDGE-CORE-2.md §6.3, §7.2, §7.3, §10.1).
//! `/card` shows it; `/card <n>` links the session to card `#n` of its repository (confirmed,
//! author the person), and takes a card's key as well; `/card unlink [<n|card key>]` takes a link
//! back; `/card pin <n|card key> <lane>` pins a lane (a signed line in the person's
//! `cards.<key8>.jsonl`) and `/card unpin <n|card key>` takes the pin back; a card the board does
//! not know is refused (T96-005); `/card close <n> [text]` and `/card comment <n> <text>` are forge writes
//! the person typed: no ask (audit F16), kept for the next sync when the forge does not answer, and
//! dropped when it refuses them for good (T102-005; `/team outbox` lists and drops the kept ones). `/card new [--from <note>] <title>` (CH4,
//! CHATS-IN-ONTOLOGY.md §7.3) shows the team-only card exactly as it would leave, and with
//! `--yes <hash>` of what was shown signs and pushes it; a person's gesture only
//! (`commands::ACTS_FOR_PERSON`). With `--forge` (V0.3.2-PART-B.md §1, FI1) it is an issue of this
//! project's repository instead ([`crate::team_issue`]), shown and confirmed the same way.

use hae_knowledge::{NodeKind, Relation, Trust};
use hae_protocol::commands::{CommandDef, Group};
use hae_protocol::visible;
use hae_team::views::Lane;
use hae_team::{CardLine, CardLineKind, Verb};

use super::team::{core, now};
use super::{Builtin, CommandCtx, KNOWLEDGE_OFF, Reply};
use crate::team::{ForgeWrite, TeamCore};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "card",
        summary: "this session's card: link or unlink it, pin a lane, close or comment on the forge, or put a new one on the board",
        args: "[<n|card key> | unlink [<n|card key>] | pin <n|card key> <lane> | unpin <n|card key> | close <n|card key> [text] | comment <n|card key> <text> | new [--forge] [--from <note>] <title>]",
        group: Group::Context,
        takes_args: true,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

const USAGE: &str = "usage: /card [<n|card key> | unlink [<n|card key>] | pin <n|card key> <backlog|next|doing|review|done> | unpin <n|card key> | close <n|card key> [text] | comment <n|card key> <text> | new [--forge] [--from <note>] <title>]";
const NEW_USAGE: &str =
    "usage: /card new [--forge] <title> | /card new [--forge] --from <note id> [title]";

fn run(ctx: &CommandCtx, args: &str) -> Result<Reply, String> {
    let team = core(ctx)?;
    let args = args.trim();
    let (verb, rest) = args.split_once(char::is_whitespace).unwrap_or((args, ""));
    let rest = rest.trim();
    match verb {
        "" => current(ctx),
        "new" => new(team, ctx, rest),
        "pin" => pin(team, rest),
        "unpin" => unpin(team, rest),
        "close" | "comment" => {
            let write = write_of(ctx, args)?;
            let team = ctx.team.clone().ok_or(crate::team::TEAM_OFF)?;
            Ok(Reply::plain(team.forge_write(write)))
        }
        "unlink" => {
            let card = match rest {
                "" => None,
                n => Some(key_of(team, n)?),
            };
            team.card_unlink(&ctx.live.session_id, card.as_deref())
                .map(Reply::plain)
        }
        n if rest.is_empty() => {
            let card = known(team, n)?;
            team.card_link(&ctx.live.session_id, Some(&card), true)
                .map(Reply::plain)
        }
        _ => Err(USAGE.into()),
    }
}

/// The forge write of `close <n> [text]` or `comment <n> <text>`.
pub(super) fn write_of(ctx: &CommandCtx, args: &str) -> Result<ForgeWrite, String> {
    let split = |s: &str| {
        let (word, rest) = s.trim().split_once(char::is_whitespace).unwrap_or((s, ""));
        (word.to_owned(), rest.trim().to_owned())
    };
    let (kind, rest) = split(args.trim());
    let (n, text) = split(&rest);
    let (_, repo, number) = card_of(core(ctx)?, &n)?;
    if kind == "comment" && text.is_empty() {
        return Err(USAGE.into());
    }
    Ok(ForgeWrite {
        repo,
        number,
        kind,
        text: (!text.is_empty()).then_some(text),
    })
}

/// The card `<n>`, `#<n>`, `[<owner>/]<repository>#<n>` or `card:…#<n>`: its key, its repository
/// and its number. T107-011: another repository's by its name, as `/kanban <repo>` reads it.
fn card_of(team: &TeamCore, n: &str) -> Result<(String, String, u64), String> {
    let n = n.strip_prefix("card:").unwrap_or(n);
    let (at, n) = n.rsplit_once('#').unwrap_or(("", n));
    let n: u64 = n.parse().map_err(|_| USAGE.to_owned())?;
    let here = team.repository().filter(|r| !r.starts_with("repo:local/"));
    let is_here = here.as_deref().is_some_and(|r| {
        let full = format!("/{}", r.trim_start_matches("repo:")).to_lowercase();
        at.is_empty() || full.ends_with(&format!("/{}", at.to_lowercase()))
    });
    let repo = match at {
        _ if is_here => here.unwrap_or_default(),
        "" => return Err("this project has no forge repository (git remote)".into()),
        name => super::kanban::named(&*team.store(), name, here.as_deref())?,
    };
    let id = repo.trim_start_matches("repo:").to_owned();
    Ok((format!("card:{id}#{n}"), repo, n))
}

/// A card's key: itself (any repository, a team-only card), or a number of this repository.
fn key_of(team: &TeamCore, n: &str) -> Result<String, String> {
    match n.strip_prefix("card:") {
        Some(_) => Ok(n.to_owned()),
        None => Ok(card_of(team, n)?.0),
    }
}

/// T96-005: [`key_of`], when it is a card a person can work on: on the board, or an issue the
/// board may not have read (a repository no sync polled yet; a number below the newest one known,
/// quiet since before the first poll). A pull request is not the card of the issue it closes.
fn known(team: &TeamCore, n: &str) -> Result<String, String> {
    let key = key_of(team, n)?;
    let store = team.store();
    let err = |e: &dyn std::fmt::Display| e.to_string();
    let node =
        (store.node(&key).map_err(|e| err(&e))?).filter(|c| c.live() && c.kind == NodeKind::Card);
    if let Some(card) = &node
        && let Some(issue) = hae_team::kanban::closes(&*store, card).map_err(|e| err(&e))?
    {
        return Err(format!(
            "{} is the pull request of {} \"{}\": name that card",
            hae_team::kanban::short(&key),
            hae_team::kanban::short(&issue.key),
            visible(&issue.label)
        ));
    }
    if node.is_some_and(|c| c.extra.get("state").is_some()) {
        return Ok(key);
    }
    let id = key.trim_start_matches("card:");
    if let Some((id, number)) = id.rsplit_once('#')
        && id.matches('/').count() == 2
        && let Ok(number) = number.parse::<u64>()
    {
        let repo = format!("repo:{id}");
        let polled = (store.node(&repo).map_err(|e| err(&e))?)
            .is_some_and(|r| r.live() && r.extra.get("forge_polled_at").is_some());
        let prefix = format!("card:{id}#");
        let newest = crate::team::newest_number(&*store, &prefix).map_err(|e| err(&e))?;
        if !polled || newest.is_some_and(|m| number > 0 && number < m) {
            return Ok(key);
        }
    }
    Err(format!(
        "no card {} on the team's board (a new issue is there after /team sync; /kanban lists them)",
        visible(hae_team::kanban::short(&key))
    ))
}

fn pin(team: &TeamCore, rest: &str) -> Result<Reply, String> {
    let (n, lane) = rest.split_once(char::is_whitespace).ok_or(USAGE)?;
    let lane = Lane::parse(lane.trim()).ok_or(USAGE)?;
    let card = known(team, n)?;
    // T96-004: a pin that would not hold is refused, not written and ignored.
    let status =
        hae_team::kanban::status(&*team.store(), &card, team.config().stalled_days, now()).ok();
    if lane < Lane::Review && status.is_some_and(|s| s.by == "inferred:pr") {
        return Err(format!(
            "{} has an open pull request, so it is in review: a pin to {} holds only until then",
            hae_team::kanban::short(&card),
            lane.as_str()
        ));
    }
    let done = write_line(team, CardLineKind::Pin, &card, Some(lane))?;
    Ok(Reply::plain(format!(
        "pinned {card} to {}: {done}",
        lane.as_str()
    )))
}

/// `/card unpin`: the person's own pin; a lead's takes back everyone's (T96-004).
fn unpin(team: &TeamCore, rest: &str) -> Result<Reply, String> {
    if rest.is_empty() || rest.contains(char::is_whitespace) {
        return Err(USAGE.into());
    }
    let card = key_of(team, rest)?;
    let me = team.me().ok_or("not joined to the team (hae team join)")?;
    let pins = || hae_team::kanban::pins(&*team.store(), &card).map_err(|e| e.to_string());
    let short = hae_team::kanban::short(&card);
    let Some((_, who)) = pins()?.into_iter().next() else {
        return Err(format!("{} is not pinned", visible(short)));
    };
    let lead = team.role() == hae_team::Role::Lead;
    if !lead && !pins()?.iter().any(|(_, by)| *by == me.account) {
        return Err(format!(
            "{} is pinned by {}: only they or a lead can take that pin back",
            visible(short),
            visible(&who)
        ));
    }
    let done = write_line(team, CardLineKind::Unpin, &card, None)?;
    let left = pins()?
        .into_iter()
        .next()
        .map_or(String::new(), |(lane, by)| {
            format!(" · still pinned to {} by {}", lane.as_str(), visible(&by))
        });
    Ok(Reply::plain(format!("unpinned {card}: {done}{left}")))
}

fn write_line(
    team: &TeamCore,
    kind: CardLineKind,
    card: &str,
    lane: Option<Lane>,
) -> Result<String, String> {
    let me = team.me().ok_or("not joined to the team (hae team join)")?;
    team.run_verb(&Verb::Card(CardLine {
        v: hae_team::FILE_VERSION,
        at: now(),
        kind,
        card: card.to_owned(),
        session: None,
        branch: None,
        lane: lane.map(|l| l.as_str().to_owned()),
        by: me.account,
    }))
}

/// The session's links in the project store: confirmed and structural first, then proposals.
fn current(ctx: &CommandCtx) -> Result<Reply, String> {
    if ctx.loaded.no_project {
        return Err(format!("/card: {}", super::NO_FOLDER));
    }
    let kc = ctx.knowledge.as_deref().ok_or(KNOWLEDGE_OFF)?;
    let store = kc.store();
    let session = store
        .node(&format!("ses:{}", ctx.live.session_id))
        .map_err(|e| e.to_string())?;
    let mut lines = Vec::new();
    if let Some(session) = session {
        let mut links = hae_team::kanban::neighbours(&**store, &session, Relation::Links, true)
            .map_err(|e| e.to_string())?;
        links.retain(|(_, n)| n.kind == NodeKind::Card);
        links.sort_by_key(|(e, _)| std::cmp::Reverse(e.trust.rank()));
        for (e, n) in links {
            let how = match e.trust {
                Trust::Confirmed => "linked",
                Trust::Structural => "linked by branch",
                Trust::Proposed => "maybe",
            };
            lines.push(format!("{how}: {} {}", n.key, visible(&n.label)));
        }
    }
    if lines.is_empty() {
        lines.push("no card for this session · /card <n> links one".to_owned());
    }
    Ok(Reply::plain(lines.join("\n")))
}

/// `/card new [--forge] [--from <note>] [title] [--yes <hash>]`: without `--yes`, the file (or the
/// issue) as it would leave; with the hash of what was shown, the write.
fn new(team: &TeamCore, ctx: &CommandCtx, rest: &str) -> Result<Reply, String> {
    let mut words = rest.split_whitespace();
    let (mut from, mut yes, mut forge, mut title) = (None, None, false, Vec::new());
    while let Some(w) = words.next() {
        match w {
            "--from" => from = Some(words.next().ok_or(NEW_USAGE)?),
            "--yes" => yes = Some(words.next().ok_or(NEW_USAGE)?),
            "--forge" => forge = true,
            w => title.push(w),
        }
    }
    let mut title = title.join(" ");
    let (mut body, mut session, mut note_id) = (String::new(), None, None);
    let file = (ctx.store.as_ref())
        .and_then(|s| s.dir.parent())
        .map(|d| crate::notes::path(d, &ctx.loaded.project_root));
    if let Some(id) = from {
        let file = file.as_deref().ok_or("no data folder with notes")?;
        let all = crate::notes::read(file);
        let note = crate::notes::find(&all, id)?;
        if title.is_empty() {
            title = title_of(&note.text);
        }
        body.clone_from(&note.text);
        session.clone_from(&note.session);
        note_id = Some(note.id.clone());
    }
    if title.trim().is_empty() {
        return Err(NEW_USAGE.into());
    }
    let note = note_id.zip(file);
    if forge {
        return issue(team, ctx, &title, &body, note, yes);
    }
    let Some(hash) = yes else {
        let view = team.card_view(
            &title,
            &body,
            session.as_deref(),
            "<made at the confirm>",
            "<now>",
        )?;
        let repo = team
            .config()
            .repository
            .as_deref()
            .unwrap_or("the team repository");
        let mut lines = vec![
            "This card would go to the team repository, signed as you:".to_owned(),
            String::new(),
            view.bytes.clone(),
        ];
        lines.extend(view.lines.iter().cloned());
        lines.push(format!(
            "Everyone who can read {} will read it; a withdrawn card stays in that repository's history.",
            visible(repo)
        ));
        let from = from_words(note.as_ref());
        lines.push(format!(
            "To put it on the board: /card new{from} {} --yes {}",
            visible(&view.file.title),
            view.hash
        ));
        return Ok(Reply::plain(lines.join("\n")).with_data(serde_json::json!({
            "card": serde_json::from_str::<serde_json::Value>(&view.bytes).unwrap_or_default(),
            "lines": view.lines,
            "hash": view.hash,
        })));
    };
    let (card, done) = team.card_new(&title, &body, session.as_deref(), hash)?;
    let mut said = format!("put {card} on the board: {done}");
    if let Some(note) = note {
        said.push_str(&link_back(ctx, &note, &card, &title)?);
    }
    Ok(Reply::plain(said).with_data(serde_json::json!({ "card": card })))
}

/// ` --from <note>` of the command that confirms a view.
fn from_words(note: Option<&(String, std::path::PathBuf)>) -> String {
    note.map(|(id, _)| format!(" --from {id}"))
        .unwrap_or_default()
}

/// The link back (§7.3): `note links card`, kept in the notes file and mirrored. ` · from note …`.
fn link_back(
    ctx: &CommandCtx,
    (id, file): &(String, std::path::PathBuf),
    card: &str,
    title: &str,
) -> Result<String, String> {
    let note = crate::notes::set_card(file, id, card)?;
    if let Some(kc) = &ctx.knowledge {
        let batch = crate::notes::mirror(
            std::slice::from_ref(&note),
            &super::secrets_of(&ctx.loaded),
            &|_| title.to_owned(),
        );
        let _ = kc.store().apply(batch, now());
    }
    Ok(format!(" · from note {}", note.id))
}

/// `/card new --forge`: the issue shown whole, or opened with the hash of what was shown.
fn issue(
    team: &TeamCore,
    ctx: &CommandCtx,
    title: &str,
    body: &str,
    note: Option<(String, std::path::PathBuf)>,
    yes: Option<&str>,
) -> Result<Reply, String> {
    let target = crate::team_issue::Target::of(team)?;
    let view = target.view(team, title, body, &super::secrets_of(&ctx.loaded))?;
    let Some(hash) = yes else {
        let shown = target.shown(&view, &from_words(note.as_ref()));
        return Ok(Reply::plain(shown).with_data(target.data(&view)));
    };
    let opened = target.issue_new(&view, hash)?;
    let mut said = opened.said;
    if let Some(note) = note {
        // The issue is there whatever becomes of the link: never an error, or it is opened twice.
        said.push_str(
            &link_back(ctx, &note, &opened.card, &view.title)
                .unwrap_or_else(|e| format!(" · note {} does not say so: {e}", note.0)),
        );
    }
    Ok(Reply::plain(said).with_data(serde_json::json!({
        "card": opened.card,
        "number": opened.made.number,
        "url": opened.made.url,
    })))
}

/// A card title from a note: its first line, cut on a word to the title's cap.
fn title_of(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default();
    let max = hae_team::cards::CARD_TITLE_MAX;
    if line.chars().count() <= max {
        return line.to_owned();
    }
    let mut out = String::new();
    for w in line.split_whitespace() {
        if out.chars().count() + w.chars().count() + 2 > max {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    }
    if out.is_empty() {
        out = line.chars().take(max - 1).collect();
    }
    out.push('…');
    out
}
