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
