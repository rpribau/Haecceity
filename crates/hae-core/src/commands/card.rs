//! `/card`: this session's card (docs/design/KNOWLEDGE-CORE-2.md §6.3, §7.2, §7.3, §10.1).
//! `/card` shows it; `/card <n>` links the session to card `#n` of its repository (confirmed,
//! author the person); `/card pin <n|card key> <lane>` pins a lane (a signed line in the person's
//! `cards.<key8>.jsonl`); `/card close <n> [text]` and `/card comment <n> <text>` are forge writes
//! the person typed: no ask (audit F16), queued offline.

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
        summary: "this session's card: link it, pin a lane, close or comment on the forge",
        args: "[<n> | pin <n|card key> <lane> | close <n> [text] | comment <n> <text>]",
        group: Group::Context,
        takes_args: true,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

const USAGE: &str = "usage: /card [<n> | pin <n|card key> <backlog|next|doing|review|done> | close <n> [text] | comment <n> <text>]";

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
