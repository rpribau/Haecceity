//! `/kanban [repo]`: the board as text (docs/design/KNOWLEDGE-CORE-2.md §7, §10.1): lanes, cards,
//! chips (`maybe N`, `stalled`, `pinned`, PRs) and the unplanned count; `--json` puts
//! `hae_team::views::Board` in `data`. The repository is this project's unless named
//! (`repo:<host>/<owner>/<name>`, `<owner>/<name>` on this project's host, or `--all`).

use hae_protocol::commands::{CommandDef, Group};
use hae_protocol::visible;

use super::team::{core, now};
use super::{Builtin, CommandCtx, Reply};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "kanban",
        summary: "the team's board: lanes, cards, unplanned sessions",
        args: "[repo | --all] [--json]",
        group: Group::Context,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

fn run(ctx: &CommandCtx, args: &str) -> Result<Reply, String> {
    let team = core(ctx)?;
    let words: Vec<&str> = args.split_whitespace().filter(|w| *w != "--json").collect();
    let here = team.repository().filter(|r| !r.starts_with("repo:local/"));
    let repo = match words.as_slice() {
        [] => here,
        ["--all"] => None,
        [r] if r.starts_with("repo:") => Some((*r).to_owned()),
        [r] if r.matches('/').count() == 1 => {
            let host = here
                .as_deref()
                .and_then(|h| {
                    h.trim_start_matches("repo:")
                        .split('/')
                        .next()
                        .map(str::to_owned)
                })
                .unwrap_or_else(|| "github.com".to_owned());
            Some(format!("repo:{host}/{r}"))
        }
        _ => return Err("usage: /kanban [repo | --all] [--json]".into()),
    };
    let board = hae_team::kanban::board(
        &*team.store(),
        repo.as_deref(),
        team.config().stalled_days,
        now(),
    )
    .map_err(|e| e.to_string())?;
    let mut board = board;
    if let Some(kc) = &ctx.knowledge {
        for c in board.lanes.iter_mut().flat_map(|l| l.cards.iter_mut()) {
            if let Some(mine) = from_note(&**kc.store(), &c.key) {
                c.came_from = Some(mine);
            }
        }
    }
    let mut out = vec![format!(
        "board of {}",
        board
            .repository
            .as_deref()
            .map_or_else(|| "every repository".into(), visible)
    )];
    for lane in &board.lanes {
        out.push(format!("{} ({})", lane.lane.as_str(), lane.cards.len()));
        for c in &lane.cards {
            let mut chips = Vec::new();
            if c.maybe > 0 {
                chips.push(format!("maybe {}", c.maybe));
            }
            if c.stalled {
                chips.push("stalled".to_owned());
            }
            if let Some(who) = c.status_by.strip_prefix("pin:") {
                chips.push(format!("pinned by {}", visible(who)));
            }
            if c.pinned_open {
                chips.push("issue still open".to_owned());
            }
            chips.extend(c.pull_requests.iter().map(|n| format!("PR #{n}")));
            out.push(format!(
                "  {} {}{}",
                c.number.map_or_else(|| c.key.clone(), |n| format!("#{n}")),
                visible(&c.title),
                if chips.is_empty() {
                    String::new()
                } else {
                    format!(" [{}]", chips.join(", "))
                }
            ));
        }
    }
    for u in &board.unplanned {
        out.push(format!(
            "unplanned in {}: {} sessions",
            visible(&u.repository),
            u.sessions.len()
        ));
    }
    let data = serde_json::to_value(&board).unwrap_or_default();
    Ok(Reply::plain(out.join("\n")).with_data(data))
}

/// CH6 (§7.3): the card's "came from" on this machine: the person's note that links it (`note
/// links card`), the turn the note `records`, and that turn's chat. `None` when no note made it.
fn from_note(store: &dyn hae_knowledge::Store, card: &str) -> Option<hae_team::CameFrom> {
    use hae_knowledge::Relation;
    let node = store.node(card).ok()??;
    let edges = store.edges_of(node.id).ok()?;
    let note = edges
        .iter()
        .filter(|e| e.relation == Relation::Links && e.dst == node.id && e.valid_to.is_none())
        .filter_map(|e| store.node_by_id(e.src).ok().flatten())
        .find(|n| n.live() && n.key.starts_with(hae_knowledge::observe::NOTE_PREFIX))?;
    let turn = (store.edges_of(note.id).ok()?.iter())
        .filter(|e| e.relation == Relation::Records && e.src == note.id && e.valid_to.is_none())
        .find_map(|e| store.node_by_id(e.dst).ok().flatten());
    let parsed = turn
        .as_ref()
        .and_then(|t| crate::chat_read::parse_turn_key(&t.key));
    let chat = parsed.and_then(|(id, _)| store.node(&format!("ses:{id}")).ok().flatten());
    Some(hae_team::CameFrom {
        chat: chat.as_ref().map(|c| c.label.clone()).unwrap_or_default(),
        day: chat
            .as_ref()
            .map(|c| crate::run::date(c.valid_from))
            .unwrap_or_default(),
        author: None,
        note: Some(if note.text.is_empty() {
            note.label.clone()
        } else {
            note.text.clone()
        }),
        turn: parsed.map(|(_, n)| n),
    })
}
