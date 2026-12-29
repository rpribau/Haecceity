//! `/kanban [repo]`: the board as text (docs/design/KNOWLEDGE-CORE-2.md §7, §10.1): lanes, cards,
//! chips (`maybe N`, `stalled`, `pinned`, PRs) and the unplanned count; `hae_team::views::Board`
//! is in `data`, and is the reply's text with `--json`. With `--all` each card names its repository.
//! The repository is this project's unless named: `repo:<host>/<owner>/<name>`, or the end of the
//! name of one the team's map holds (`<name>`, `<owner>/<name>`, `<host>/<owner>/<name>`).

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

/// The repository of `/kanban <args>`; `None`: every one.
pub(super) fn repository(
    team: &crate::team::TeamCore,
    args: &str,
) -> Result<Option<String>, String> {
    let words: Vec<&str> = args.split_whitespace().filter(|w| *w != "--json").collect();
    let here = team.repository().filter(|r| !r.starts_with("repo:local/"));
    Ok(match words.as_slice() {
        [] => here,
        ["--all"] => None,
        [r] if r.starts_with("repo:") => Some((*r).to_owned()),
        [r] if !r.starts_with('-') => Some(named(&*team.store(), r, here.as_deref())?),
        _ => return Err("usage: /kanban [repo | --all] [--json]".into()),
    })
}

/// The one repository whose forge rows a look at the board may read again: the one shown, of
/// every one this project's.
pub(super) fn to_refresh(team: &crate::team::TeamCore, args: &str) -> Option<String> {
    let here = || team.repository().filter(|r| !r.starts_with("repo:local/"));
    repository(team, args).ok()?.or_else(here)
}

/// `owner/name` of `repo:<host>/owner/name`.
fn short_repository(key: &str) -> &str {
    let id = key.strip_prefix("repo:").unwrap_or(key);
    id.split_once('/').map_or(id, |(_, name)| name)
}

/// How long ago, for the person.
fn ago(secs: u64) -> String {
    match secs {
        s if s < 60 => format!("{s} s ago"),
        s if s < 3_600 => format!("{} min ago", s / 60),
        s if s < 86_400 => format!("{} h ago", s / 3_600),
        s => format!("{} d ago", s / 86_400),
    }
}

fn run(ctx: &CommandCtx, args: &str) -> Result<Reply, String> {
    let team = core(ctx)?;
    let json = args.split_whitespace().any(|w| w == "--json");
    let repo = repository(team, args)?;
    // T102-008: a front end that stays is told when the forge had something newer; one that
    // leaves with the reply has waited for it already (`finish`).
    if let (Some(repo), Some(team)) = (to_refresh(team, args), &ctx.team) {
        team.refresh_board_beside(repo);
    }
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
    let data = serde_json::to_value(&board).unwrap_or_default();
    if json {
        return Ok(Reply::plain(data.to_string()).with_data(data));
    }
    let mut out = vec![format!(
        "board of {} · {}",
        board.repository.as_deref().map_or_else(
            || "every repository".into(),
            |r| visible(short_repository(r))
        ),
        match board.cached_age {
            Some(age) => format!("the forge was read {}", ago(age)),
            None => "the forge was never read for it (/team sync)".into(),
        }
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
            // `#n` alone is a card of the one repository shown; a team-only card has no number.
            let all = board.repository.is_none();
            if let (true, None, Some(repo)) = (all, c.number, &c.repository) {
                chips.push(format!("about {}", visible(repo)));
            }
            out.push(format!(
                "  {} {}{}",
                match c.number {
                    Some(n) if !all => format!("#{n}"),
                    _ => visible(hae_team::kanban::short(&c.key)),
                },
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
    Ok(Reply::plain(out.join("\n")).with_data(data))
}

/// The board as a file for people without Haecceity (docs/design/V0.3.2-PART-B.md §2).
pub struct BoardExport {
    /// The file's name, made of the team's.
    pub name: String,
    pub html: String,
    /// `12 cards in 5 lanes; the forge was read 12 min ago`.
    pub said: String,
}

/// `hae team export` and the wire's `team/export`: the board of `repository` (every one when `None`) as the
/// team store of this machine has it. Reads only: no sync, no forge, and nothing is created.
pub fn export_board(
    config: &hae_config::TeamConfig,
    data_dir: &std::path::Path,
    repository: Option<&str>,
) -> Result<BoardExport, String> {
    let words = |e: &dyn std::fmt::Display| visible(&e.to_string());
    let Some(remote) = config.repository.as_deref() else {
        return Err("no team yet: start or join one on the Team page".into());
    };
    let team = hae_team::TeamPaths::new(data_dir, remote);
    let store = hae_knowledge::SqliteStore::open_read_only(&team.store_dir())
        .map_err(|e| words(&e))?
        .ok_or("nothing of the team is on this machine yet: join it or sync it on the Team page")?;
    let state = hae_team::state::State::load(&team).map_err(|e| words(&e))?;
    let repository = repository
        .map(|r| named(&store, r.trim_start_matches("repo:"), None))
        .transpose()?;
    let now = now();
    let board =
        hae_team::kanban::published_board(&store, repository.as_deref(), config.stalled_days, now)
            .map_err(|e| words(&e))?;
    // Before a verified roster the team has no name: its repository's.
    let address = hae_protocol::text::safe_url(remote);
    let name = match &state.roster {
        Some(r) if !r.name.is_empty() => &r.name,
        _ => (address.trim_end_matches('/').rsplit('/').next())
            .map_or("", |n| n.trim_end_matches(".git")),
    };
    let cards: usize = board.lanes.iter().map(|l| l.cards.len()).sum();
    Ok(BoardExport {
        name: hae_team::export::file_name(name, now),
        html: hae_team::export::html(&board, name, state.last_sync, now),
        said: format!(
            "{cards} {} in {} lanes; {}",
            if cards == 1 { "card" } else { "cards" },
            board.lanes.len(),
            board.cached_age.map_or_else(
                || "the forge was never read".into(),
                |age| format!("the forge was read {}", ago(age))
            )
        ),
    })
}

/// The key of the one repository of the team's map that `name` ends (T103-010); of several, the
/// one on the host of `here`, this project's.
pub(super) fn named(
    store: &dyn hae_knowledge::Store,
    name: &str,
    here: Option<&str>,
) -> Result<String, String> {
    let nodes = hae_team::kanban::nodes_of(store, &[hae_knowledge::NodeKind::Repository])
        .map_err(|e| e.to_string())?;
    let full = |key: &str| key.trim_start_matches("repo:").to_owned();
    let known: Vec<String> = (nodes.into_iter())
        .map(|n| n.key)
        .filter(|k| !k.starts_with("repo:local/"))
        .collect();
    let end = format!("/{}", name.to_lowercase());
    let mut found: Vec<&String> = (known.iter())
        .filter(|k| format!("/{}", full(k).to_lowercase()).ends_with(&end))
        .collect();
    let host = |key: &str| full(key).split('/').next().map(str::to_owned);
    if found.len() > 1
        && let Some(here) = here
    {
        let near = |k: &&String| host(k) == host(here);
        if found.iter().filter(|k| near(k)).count() == 1 {
            found.retain(near);
        }
    }
    let list = |keys: Vec<String>| match keys.len() {
        0 => "none yet (/team sync)".to_owned(),
        n => {
            let shown: Vec<String> = keys.iter().take(20).map(|k| visible(&full(k))).collect();
            let more = if n > 20 { ", …" } else { "" };
            format!("{}{more}", shown.join(", "))
        }
    };
    match found.as_slice() {
        [one] => Ok((*one).clone()),
        [] => Err(format!(
            "the team's map has no repository {}; it has: {}",
            visible(name),
            list(known)
        )),
        several => Err(format!(
            "{} is more than one repository: {}",
            visible(name),
            list(several.iter().map(|k| (*k).clone()).collect())
        )),
    }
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
