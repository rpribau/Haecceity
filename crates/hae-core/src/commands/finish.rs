//! T99-001: the commands whose work runs beside their reply (`/card close`, `/card comment`,
//! `/team sync`, `/knowledge rebuild`, the forge read of an old `/kanban`), for an engine no person drives. Its front end (`hae run`)
//! leaves with the reply, so the engine finishes the work first and the reply says what became
//! of it. The terminal and the page answer at once and hear of the end by an event.

use std::sync::Arc;

use hae_protocol::{AgentEvent, Op};
use tokio_util::sync::CancellationToken;

use super::{CommandCtx, builtin, event};
use crate::knowledge::KnowledgeCore;
use crate::team::{ForgeWrite, TeamCore};

pub(crate) struct Finish {
    name: String,
    job: Job,
}

enum Job {
    Write(Arc<TeamCore>, ForgeWrite),
    Sync(Arc<TeamCore>),
    Rebuild(Arc<KnowledgeCore>, bool, Box<CommandCtx>),
    /// The arguments, and the repository to read again.
    Board(Arc<TeamCore>, String, String, Box<CommandCtx>),
}

/// How long `/kanban` waits for the forge before it shows the rows it has.
const BOARD_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// `Some` when the engine awaits [`Finish::answer`] instead of the synchronous handler, which
/// still answers every other form (a wrong one with its usage).
pub(crate) fn of(ctx: &CommandCtx, name: &str, args: &str) -> Option<Finish> {
    if ctx.config_write {
        return None;
    }
    let name = builtin(name)?.def.name;
    let words: Vec<&str> = args.split_whitespace().collect();
    let job = match (name, words.as_slice()) {
        ("card", ["close" | "comment", ..]) => {
            Job::Write(ctx.team.clone()?, super::card::write_of(ctx, args).ok()?)
        }
        ("team", ["sync"]) => Job::Sync(ctx.team.clone()?),
        ("knowledge", ["rebuild"] | ["rebuild", "--all"]) => Job::Rebuild(
            ctx.knowledge.clone()?,
            words.len() == 2,
            Box::new(ctx.clone()),
        ),
        ("kanban", _) => {
            let team = ctx.team.clone()?;
            let repo = super::kanban::to_refresh(&team, args)?;
            Job::Board(team, args.to_owned(), repo, Box::new(ctx.clone()))
        }
        _ => return None,
    };
    Some(Finish {
        name: name.to_owned(),
        job,
    })
}

impl Finish {
    pub(crate) async fn answer(self, cancel: &CancellationToken) -> (AgentEvent, Vec<Op>) {
        let result = match self.job {
            Job::Write(team, write) => team.forge_write_now(write).await,
            Job::Sync(team) => team.sync_now().await,
            Job::Board(team, args, repo, ctx) => {
                let _ = tokio::time::timeout(BOARD_WAIT, team.refresh_board(&repo)).await;
                return super::answer(&ctx, "kanban", &args);
            }
            Job::Rebuild(kc, all, ctx) => {
                kc.build(Some(all));
                if cancel.run_until_cancelled(kc.settled()).await.is_none() {
                    Err("interrupted: the map is rebuilt when hae next starts here".to_owned())
                } else {
                    // The map as it is now, in `/knowledge status`'s words.
                    return super::answer(&ctx, "knowledge", "status");
                }
            }
        };
        event(self.name, result.map(super::Reply::plain))
    }
}
