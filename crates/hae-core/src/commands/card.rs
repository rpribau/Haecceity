//! `/card`: this session's card (docs/design/KNOWLEDGE-CORE-2.md §6.3, §7.2, §7.3, §10.1).
//! `/card` shows it; `/card <n>` links the session to card `#n` of its repository (confirmed,
//! author the person); `/card pin <n|card key> <lane>` pins a lane (a signed line in the person's
//! `cards.<key8>.jsonl`); `/card close <n> [text]` and `/card comment <n> <text>` are forge writes
//! the person typed: no ask (audit F16), queued offline. `/card new [--from <note>] <title>` (CH4,
//! CHATS-IN-ONTOLOGY.md §7.3) shows the team-only card exactly as it would leave, and with
//! `--yes <hash>` of what was shown signs and pushes it; a person's gesture only
//! (`commands::ACTS_FOR_PERSON`).

use hae_knowledge::{NodeKind, Relation, Trust};
use hae_protocol::commands::{CommandDef, Group};
use hae_protocol::visible;
use hae_team::views::Lane;
use hae_team::{CardLine, CardLineKind, Verb};

use super::team::{core, now};
use super::{Builtin, CommandCtx, KNOWLEDGE_OFF, Reply};
use crate::team::ForgeWrite;

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "card",
        summary: "this session's card: link it, pin a lane, close or comment on the forge, or put a new one on the board",
        args: "[<n> | pin <n|card key> <lane> | close <n> [text] | comment <n> <text> | new [--from <note>] <title>]",
        group: Group::Context,
        takes_args: true,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

const USAGE: &str = "usage: /card [<n> | pin <n|card key> <backlog|next|doing|review|done> | close <n> [text] | comment <n> <text> | new [--from <note>] <title>]";
const NEW_USAGE: &str = "usage: /card new <title> | /card new --from <note id> [title]";

fn run(ctx: &CommandCtx, args: &str) -> Result<Reply, String> {
    let team = core(ctx)?;
    let args = args.trim();
    let (verb, rest) = args.split_once(char::is_whitespace).unwrap_or((args, ""));
    let rest = rest.trim();
    let card_of = |n: &str| -> Result<(String, String, u64), String> {
        let n: u64 = n
            .trim_start_matches('#')
            .parse()
            .map_err(|_| USAGE.to_owned())?;
        let repo = team
            .repository()
            .filter(|r| !r.starts_with("repo:local/"))
            .ok_or("this project has no forge repository (git remote)")?;
        let id = repo.trim_start_matches("repo:").to_owned();
        Ok((format!("card:{id}#{n}"), repo, n))
    };
    match verb {
        "" => current(ctx),
        "new" => new(ctx, rest),
        "pin" => {
            let (n, lane) = rest.split_once(char::is_whitespace).ok_or(USAGE)?;
            let lane = Lane::parse(lane.trim()).ok_or(USAGE)?;
            // a card key (any repository, a team-only card) or a number of this repository
            let card = match n.strip_prefix("card:") {
                Some(_) => n.to_owned(),
                None => card_of(n)?.0,
            };
            let me = team.me().ok_or("not joined to the team (hae team join)")?;
            let line = CardLine {
                v: hae_team::FILE_VERSION,
                at: now(),
                kind: CardLineKind::Pin,
                card: card.clone(),
                session: None,
                branch: None,
                lane: Some(lane.as_str().to_owned()),
                by: me.account,
            };
            let done = team.run_verb(&Verb::Card(line))?;
            Ok(Reply::plain(format!(
                "pinned {card} to {}: {done}",
                lane.as_str()
            )))
        }
        "close" | "comment" => {
            let (n, text) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            let (_, repo, number) = card_of(n)?;
            let text = text.trim();
            if verb == "comment" && text.is_empty() {
                return Err(USAGE.into());
            }
            let team = ctx.team.clone().ok_or(crate::team::TEAM_OFF)?;
            Ok(Reply::plain(team.forge_write(ForgeWrite {
                repo,
                number,
                kind: verb.to_owned(),
                text: (!text.is_empty()).then(|| text.to_owned()),
            })))
        }
        n if rest.is_empty() => {
            let (card, _, _) = card_of(n)?;
            team.card_link(&ctx.live.session_id, Some(&card), true)
                .map(Reply::plain)
        }
        _ => Err(USAGE.into()),
    }
}

/// The session's links in the project store: confirmed and structural first, then proposals.
fn current(ctx: &CommandCtx) -> Result<Reply, String> {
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

/// `/card new [--from <note>] [title] [--yes <hash>]`: without `--yes`, the file as it would
/// leave; with the hash of what was shown, the write.
fn new(ctx: &CommandCtx, rest: &str) -> Result<Reply, String> {
    let team = core(ctx)?;
    let mut words = rest.split_whitespace();
    let (mut from, mut yes, mut title) = (None, None, Vec::new());
    while let Some(w) = words.next() {
        match w {
            "--from" => from = Some(words.next().ok_or(NEW_USAGE)?),
            "--yes" => yes = Some(words.next().ok_or(NEW_USAGE)?),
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
        let from = note_id
            .as_deref()
            .map(|n| format!(" --from {n}"))
            .unwrap_or_default();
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
    // The link back (§7.3): `note links card`, kept in the notes file and mirrored.
    if let (Some(id), Some(file)) = (note_id, file) {
        let note = crate::notes::set_card(&file, &id, &card)?;
        if let Some(kc) = &ctx.knowledge {
            let title = title.clone();
            let batch = crate::notes::mirror(
                std::slice::from_ref(&note),
                &super::secrets_of(&ctx.loaded),
                &|_| title.clone(),
            );
            let _ = kc.store().apply(batch, now());
        }
        said.push_str(&format!(" · from note {}", note.id));
    }
    Ok(Reply::plain(said).with_data(serde_json::json!({ "card": card })))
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
