//! `/team`: the team's status and the person's controls (docs/design/KNOWLEDGE-CORE-2.md §10.1):
//! `sync`, `publish [<chat id>] [--view]`, `outbox [drop <id>|all]`, `withdraw <packet>`, `show <id>`, `mute|unmute|allow <id>`,
//! `distrust|trust <account>`, `triage [--evaluate]`; `--json` puts the view in `data` (the
//! shapes of `hae_team::views`). Every text from the team passes `visible`. CH8
//! (CHATS-IN-ONTOLOGY.md §8.2): `share note <id>` and `share turn <n>` show a piece of a chat
//! exactly as it would leave, and with `--yes <hash>` of what was shown sign and push it; off
//! unless `team.chats.share` is on in the person's own config, a person's gesture only
//! (`commands::ACTS_FOR_PERSON`), no shell form (`[A13]`).

use hae_knowledge::{Batch, Evidence, NewEdge, NewNode, NodeKind, Origin, Relation, Trust};
use hae_protocol::Op;
use hae_protocol::commands::{CommandDef, Group};
use hae_protocol::text::visible_lines;
use hae_protocol::visible;
use hae_team::views::{DirectiveState, TeamStatus, Triage};
use hae_team::{CardLine, CardLineKind, Role, Verb};

use super::{Builtin, CommandCtx, Reply};
use crate::team::{TEAM_OFF, TeamCore};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "team",
        summary: "your team: status, sync, publish this session's work record, share a piece of a chat, directives, triage",
        args: "[status | start|join <remote> --plan|--confirm <hash> | people --forge | sync | publish [<chat id>] [--view] | outbox [drop <id>|all] | withdraw <packet> | share note <id> | share turn <n> [--from <a> --to <b>] | show <id> | mute|unmute|allow <id> | distrust|trust <account> | triage [--evaluate] | triage confirm <repo> <branch|-> <card> | triage none <repo> <branch|->] [--json]",
        group: Group::Context,
        takes_args: true,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

const USAGE: &str = "usage: /team [status | sync | publish [<chat id>] [--view | --yes <hash>] | outbox [drop <id>|all] | withdraw <packet> | share note <id> | share turn <n> [--from <a> --to <b>] | show <id> | mute|unmute|allow <id> | distrust|trust <account> | triage [--evaluate] | triage confirm <repo key> <branch|-> <card key> | triage none <repo key> <branch|->] [--json]";

/// The team, or the line that says there is none.
pub(super) fn core(ctx: &CommandCtx) -> Result<&TeamCore, String> {
    ctx.team.as_deref().ok_or_else(|| TEAM_OFF.to_owned())
}

pub(super) fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn run(ctx: &CommandCtx, args: &str) -> Result<Reply, String> {
    // The box of `share … --text` keeps its spacing and its lines: read before the split.
    if let Some(rest) = args.trim_start().strip_prefix("share")
        && rest.is_empty() | rest.starts_with(char::is_whitespace)
    {
        return share(ctx, core(ctx)?, rest.trim());
    }
    let words: Vec<&str> = args.split_whitespace().filter(|w| *w != "--json").collect();
    match words.first() {
        Some(&("start" | "join")) => return start_verb(ctx, &words),
        Some(&"people") => return people(ctx, &words),
        None | Some(&"status") if ctx.team.is_none() && words.len() < 2 => return start_data(ctx),
        _ => {}
    }
    let team = core(ctx)?;
    match words.as_slice() {
        [] | ["status"] => Ok(status(team)),
        ["sync"] => Ok(Reply::plain("syncing the team…").then(Op::TeamSync {})),
        ["publish", rest @ ..] => {
            let mut named: Vec<&&str> = rest.iter().filter(|w| **w != "--view").collect();
            let mut shown = None;
            if let Some(at) = named.iter().position(|w| **w == "--yes") {
                shown = Some(**named.get(at + 1).ok_or(USAGE)?);
                named.drain(at..at + 2);
            }
            let session = match named.as_slice() {
                [] => team.to_publish(&ctx.live.session_id),
                [chat] if !chat.starts_with('-') => team.named_to_publish(chat)?,
                _ => return Err(USAGE.into()),
            };
            // T119-008: with no chat named, say which command publishes an earlier one.
            let said = |why: String| {
                let empty = named.is_empty() && why == hae_team::packet::Refusal::Empty.to_string();
                match empty.then(|| team.earlier_to_publish(&session)).flatten() {
                    Some(id) => format!(
                        "nothing to publish in this chat; an earlier one: /team publish {}",
                        visible(&id)
                    ),
                    None => why,
                }
            };
            if rest.contains(&"--view") {
                let packet = team.build(&session).map_err(|e| said(e.to_string()))?;
                let mut data = serde_json::to_value(&packet).unwrap_or_default();
                data["hash"] = packet.view_hash().into();
                // shortcut: the JSON is the view until TK2's `packet::view` lands, then that text.
                let mut text = match hae_team::packet::view(&packet) {
                    t if t.is_empty() => serde_json::to_string_pretty(&packet).unwrap_or_default(),
                    t => t,
                };
                if let Some(partly) = team.partly_said(&session, &packet) {
                    text = format!("{}\n{partly}", text.trim_end());
                }
                // Its lines stay lines (T98-006).
                return Ok(Reply::plain(visible_lines(&text)).with_data(data));
            }
            // shortcut: git runs on the command's thread (seconds at most); a background job with
            // a reply event when the protocol has one.
            (team.publish_now(&session, shown))
                .map(Reply::plain)
                .map_err(said)
        }
        ["outbox"] => Ok(outbox(team)),
        ["outbox", "drop", id] => team.outbox_drop(id).map(Reply::plain),
        ["withdraw", packet] => team
            .withdraw(packet)
            .map(|done| Reply::plain(format!("withdrawn {packet}: {done}"))),
        ["show", id] => show(team, id),
        [
            verb @ ("mute" | "unmute" | "allow" | "distrust" | "trust"),
            value,
        ] => team.set_local(verb, value).map(Reply::plain),
        ["triage"] | ["triage", "--evaluate"] => triage(team, words.len() == 2),
        ["triage", "confirm", repo, branch, card] => act(team, repo, branch, Some(card)),
        ["triage", "none", repo, branch] => act(team, repo, branch, None),
        _ => Err(USAGE.into()),
    }
}

/// TS1 (V0.3.1 §12): the reads and writes of a team not open yet, over this engine's config,
/// data folder and project.
fn start_env(ctx: &CommandCtx) -> Result<crate::team_start::Env<'_>, String> {
    let data_dir = (ctx.store.as_ref())
        .and_then(|s| s.dir.parent())
        .ok_or("no data folder for a team on this machine")?;
    Ok(crate::team_start::Env {
        config: &ctx.loaded.config,
        data_dir,
        project_root: &ctx.loaded.project_root,
        user_file: ctx
            .loaded
            .user_dir
            .as_deref()
            .map(hae_config::write::user_file),
    })
}

const START_USAGE: &str = "usage: /team start <remote> --plan | --confirm <hash>; /team join <remote> [--lead-key SHA256:…] --plan | --confirm <hash>; /team people --forge";

/// `/team` with no team open: the start page's data (local reads only).
fn start_data(ctx: &CommandCtx) -> Result<Reply, String> {
    let start = crate::team_start::start_data(&start_env(ctx)?);
    Ok(Reply::plain("no team yet · /team start <remote> --plan")
        .with_data(serde_json::json!({ "start": start })))
}

/// `/team start|join <remote> … --plan | --confirm <hash>` (§12.2 item 4). Both forms write
/// toward the forge and the person's config, so they run only where a person drives the engine
/// (S2's gate, T54B §4.3 rule 1); `hae serve` takes them only from a paired page.
fn start_verb(ctx: &CommandCtx, words: &[&str]) -> Result<Reply, String> {
    use hae_team::start::Verb;
    if !ctx.config_write {
        return Err(format!(
            "/team {} writes to a forge and your settings, so only a person can use it: in \
             the terminal or on the web page (not hae run, an editor or a model)",
            words[0]
        ));
    }
    if ctx.team.is_some() {
        return Err("a team is open on this machine: one team per person".into());
    }
    let verb = if words[0] == "start" {
        Verb::Start
    } else {
        Verb::Join
    };
    let (mut remote, mut lead_keys, mut mode) = (None, Vec::new(), None);
    let mut rest = words[1..].iter();
    while let Some(w) = rest.next() {
        match *w {
            "--plan" => mode = Some(None),
            "--confirm" => mode = Some(Some(*rest.next().ok_or(START_USAGE)?)),
            "--lead-key" if verb == Verb::Join => {
                let fp = rest.next().ok_or(START_USAGE)?;
                if !fp.starts_with("SHA256:") {
                    return Err("--lead-key takes a SHA256:… fingerprint".into());
                }
                lead_keys.push((*fp).to_owned());
            }
            w if remote.is_none() && !w.starts_with('-') => remote = Some(w),
            _ => return Err(START_USAGE.into()),
        }
    }
    let (Some(remote), Some(mode)) = (remote, mode) else {
        return Err(START_USAGE.into());
    };
    let env = start_env(ctx)?;
    let Some(hash) = mode else {
        let plan = crate::team_start::plan(&env, verb, remote, &lead_keys);
        return Ok(Reply::plain(plan_text(&plan)).with_data(serde_json::json!({ "plan": plan })));
    };
    use crate::team_start::Confirmed;
    Ok(
        match crate::team_start::confirm(&env, verb, remote, &lead_keys, hash) {
            Confirmed::Done(done) => {
                Reply::plain(done_text(&done)).with_data(serde_json::json!({ "done": done }))
            }
            Confirmed::DoneWithoutConfig(done, refused) => {
                Reply::plain(format!("{}\nrefused: {}", done_text(&done), refused.text))
                    .with_data(serde_json::json!({ "done": done, "refused": refused }))
            }
            Confirmed::Refused(refused) => Reply::plain(format!("refused: {}", refused.text))
                .with_data(serde_json::json!({ "refused": refused })),
        },
    )
}

fn plan_text(p: &hae_team::start::TeamPlan) -> String {
    use hae_team::start::Where;
    let mut out = vec![format!(
        "{} {} as {} · found {}",
        if p.verb == hae_team::start::Verb::Start {
            "start"
        } else {
            "join"
        },
        p.repository,
        p.account,
        serde_json::to_value(p.found)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default()
    )];
    if let Some(t) = &p.team {
        out.push(format!(
            "team {} · leads {} · {} members (named in the roster, not yet verified on this machine)",
            t.name,
            t.leads.join(", "),
            t.members
        ));
    }
    for s in &p.steps {
        let place = match s.place {
            Where::Machine => "on this machine",
            Where::Forge => "on the forge",
            Where::Config => "in your settings",
        };
        out.push(format!("- {place}: {}", s.what));
    }
    for n in &p.not_done {
        out.push(format!("- not done: {n}"));
    }
    match (&p.blocked, &p.hash) {
        (Some(b), _) => out.push(format!("refused: {}", b.text)),
        (None, Some(h)) => out.push(format!(
            "end of the plan · /team {} {} --confirm {h}",
            if p.verb == hae_team::start::Verb::Start {
                "start"
            } else {
                "join"
            },
            p.repository
        )),
        (None, None) => {}
    }
    out.join("\n")
}

fn done_text(d: &hae_team::start::TeamDone) -> String {
    let mut out = vec![format!(
        "{} on {} ({})",
        if d.verb == hae_team::start::Verb::Start {
            "team started"
        } else {
            "joined"
        },
        d.repository,
        d.branch
    )];
    out.extend(d.next.iter().map(|n| match &n.copy {
        Some(c) => format!("- {} {c}", n.what),
        None => format!("- {}", n.what),
    }));
    out.join("\n")
}

/// `/team people --forge`: the working repository's collaborators, asked on the click only.
fn people(ctx: &CommandCtx, words: &[&str]) -> Result<Reply, String> {
    if words != ["people", "--forge"] {
        return Err(START_USAGE.into());
    }
    Ok(match crate::team_start::collaborators(&start_env(ctx)?) {
        Ok(c) => {
            let mut text = vec![match c.people.is_empty() {
                true => format!("the forge lists nobody who can push to {}", c.repository),
                false => format!("people who can push to {}, from the forge:", c.repository),
            }];
            text.extend(c.people.iter().map(|p| match &p.role {
                Some(r) => format!("  {} ({r})", p.login),
                None => format!("  {}", p.login),
            }));
            if c.more {
                text.push("  … more on the forge".into());
            }
            Reply::plain(text.join("\n")).with_data(serde_json::json!({ "collaborators": c }))
        }
        // With a team open there is no start page for it to refuse on (T99-002).
        Err(refused) if ctx.team.is_some() => return Err(format!("refused: {}", refused.text)),
        Err(refused) => Reply::plain(format!("refused: {}", refused.text))
            .with_data(serde_json::json!({ "refused": refused })),
    })
}

fn status(team: &TeamCore) -> Reply {
    let s = team.status();
    let mut data = serde_json::to_value(&s).unwrap_or_default();
    // CH8: the chat sharing level, in words (`excerpts` in capitals, as `auto` is).
    let level = team.config().chats.level();
    if let Some(o) = data.as_object_mut() {
        o.insert("chats_share".into(), level.into());
        // CH5: whether this build shares excerpts at all, so a surface draws the share-turn
        // gesture only where the engine would answer it.
        o.insert(
            "chats_excerpts".into(),
            hae_team::chat::EXCERPTS_IN_THIS_BUILD.into(),
        );
    }
    let mut text = status_text(&s);
    if s.team.is_some() {
        text.push('\n');
        text.push_str(&share_line(level));
    }
    Reply::plain(text).with_data(data)
}

/// `/team outbox` (T102-005): what this machine keeps for the next sync, and how to drop it;
/// then what the forge refused for good, with its text, until it is dropped too (T106-002).
fn outbox(team: &TeamCore) -> Reply {
    let kept = team.outbox();
    let mut text: Vec<String> = (kept.iter())
        .map(|(id, what)| format!("{id}  {what}"))
        .collect();
    text.push(match kept.is_empty() {
        true => "nothing waits to be sent".into(),
        false => "the next sync sends them · /team outbox drop <id>|all: never send it".into(),
    });
    let refused = crate::team::refused(&team.paths());
    if !refused.is_empty() {
        text.push("not sent (/team outbox drop <id>|all: no longer listed):".into());
        text.extend(refused.iter().map(|(id, line)| format!("{id}  {line}")));
    }
    let rows = |of: &[(String, String)]| -> Vec<_> {
        (of.iter())
            .map(|(id, what)| serde_json::json!({ "id": id, "what": what }))
            .collect()
    };
    let data = serde_json::json!({ "outbox": rows(&kept), "refused": rows(&refused) });
    Reply::plain(text.join("\n")).with_data(data)
}

/// The `/team` line of `team.chats.share`.
fn share_line(level: &str) -> String {
    match level {
        "excerpts" if hae_team::chat::EXCERPTS_IN_THIS_BUILD => "chat sharing: EXCERPTS (a \
             note or a passage of a chat can leave, one gesture each, read in full first)"
            .into(),
        "excerpts" => {
            "chat sharing: excerpts (notes only: this build does not share excerpts)".into()
        }
        "notes" => {
            "chat sharing: notes (a note can leave, one gesture each, read in full first)".into()
        }
        _ => "chat sharing: off (nothing said in a chat leaves; the web page changes it: \
             Settings › Team and forges › Sharing from a chat)"
            .into(),
    }
}

const SHARE_USAGE: &str = "usage: /team share note <id> | /team share turn <n> [--from <a>] \
     [--to <b>] [--about <path>[:<a>-<b>]]… [--no-title] [--yes <hash>] [--text <the box>]";

/// `/team share note <id>` and `/team share turn <n> [--from <a> --to <b>]` (§8.2): without
/// `--yes`, the piece as it would leave; with the hash of what was shown, the write. `--text`
/// (last, to the end) is the box as the person left it; else the note, or the turn's lines
/// `a..=b` of its prompt and final answer.
fn share(ctx: &CommandCtx, team: &TeamCore, rest: &str) -> Result<Reply, String> {
    use hae_team::chat::{PieceKind, SaidBy};
    // Nothing is read with sharing off: no note, no session file.
    if team.config().chats.level() == "off" {
        return Err(hae_team::chat::SHARING_OFF.into());
    }
    let (head, boxed) = match rest.find("--text") {
        Some(i) => (&rest[..i], Some(rest[i + "--text".len()..].trim())),
        None => (rest, None),
    };
    let mut words = head.split_whitespace();
    let what = words.next().ok_or(SHARE_USAGE)?;
    let which = words.next().ok_or(SHARE_USAGE)?;
    let (mut from, mut to, mut yes, mut keep_title, mut about) =
        (None, None, None, true, Vec::new());
    let mut echo = vec![what.to_owned(), which.to_owned()];
    while let Some(w) = words.next() {
        let mut value = || words.next().map(str::to_owned).ok_or(SHARE_USAGE);
        match w {
            "--from" => from = Some(value()?.parse::<usize>().map_err(|_| SHARE_USAGE)?),
            "--to" => to = Some(value()?.parse::<usize>().map_err(|_| SHARE_USAGE)?),
            "--yes" => {
                yes = Some(value()?);
                continue;
            }
            "--no-title" => keep_title = false,
            "--about" => about.push(about_of(ctx, &value()?)?),
            _ => return Err(SHARE_USAGE.into()),
        }
        echo.push(w.to_owned());
        if w != "--no-title" {
            echo.push(match w {
                "--from" => from.unwrap_or_default().to_string(),
                "--to" => to.unwrap_or_default().to_string(),
                _ => about.last().map(about_word).unwrap_or_default(),
            });
        }
    }
    let saved = |id: &str| (ctx.store.as_ref()).and_then(|s| s.load(id).ok());
    let (kind, session, sources, default, card, day, numbered);
    match what {
        "note" => {
            let file = (ctx.store.as_ref())
                .and_then(|s| s.dir.parent())
                .map(|d| crate::notes::path(d, &ctx.loaded.project_root))
                .ok_or("no data folder with notes")?;
            let all = crate::notes::read(&file);
            let note = crate::notes::find(&all, which)?.clone();
            let who = if note.said_by == "model" {
                SaidBy::Model
            } else {
                SaidBy::Person
            };
            kind = PieceKind::Note;
            day = hae_team::day_of(
                (note.session.as_deref())
                    .and_then(saved)
                    .map_or(note.at, |s| s.created_at),
            );
            default = note.text.clone();
            sources = vec![(who, note.text.clone())];
            session = note.session.clone();
            card = note.card.clone();
            numbered = Vec::new();
        }
        "turn" => {
            // Level 3 is refused before the session file is read (the builder checks again).
            if !hae_team::chat::EXCERPTS_IN_THIS_BUILD {
                return Err(hae_team::chat::EXCERPTS_OFF.into());
            }
            if team.config().chats.level() != "excerpts" {
                return Err(hae_team::chat::NEEDS_EXCERPTS.into());
            }
            let n: u32 = which.parse().map_err(|_| SHARE_USAGE)?;
            let chat = super::saved_session(ctx)?;
            let (prompt, answer) =
                turn_text(ctx, &chat, n).ok_or_else(|| format!("this chat has no turn {n}"))?;
            let lines: Vec<(SaidBy, &str)> = (prompt.lines().map(|l| (SaidBy::Person, l)))
                .chain(answer.lines().map(|l| (SaidBy::Model, l)))
                .collect();
            let (a, b) = (from.unwrap_or(1), to.unwrap_or(lines.len()));
            if a == 0 || a > b || b > lines.len() {
                return Err(format!(
                    "turn {n} has {} lines (its prompt and final answer); choose with --from <a> \
                     --to <b>",
                    lines.len()
                ));
            }
            kind = PieceKind::Excerpt;
            day = hae_team::day_of(chat.created_at);
            default = (lines[a - 1..b].iter().map(|(_, l)| *l))
                .collect::<Vec<_>>()
                .join("\n");
            numbered = (lines.iter().enumerate())
                .map(|(i, (who, l))| {
                    serde_json::json!({"n": i + 1, "said_by": who, "text": visible(l)})
                })
                .collect();
            sources = vec![(SaidBy::Person, prompt), (SaidBy::Model, answer)];
            session = Some(chat.id.clone());
            card = None;
        }
        _ => return Err(SHARE_USAGE.into()),
    }
    let text = boxed.map_or(default, str::to_owned);
    let sources: Vec<(SaidBy, &str)> = sources.iter().map(|(w, s)| (*w, s.as_str())).collect();
    let share = crate::team::Share {
        kind,
        text: &text,
        sources: &sources,
        session: session.as_deref(),
        day: &day,
        keep_title,
        about: &about,
        card: card.as_deref(),
    };
    let Some(hash) = yes else {
        let view = team.share_view(&share, "<made at the confirm>", now())?;
        let repo = crate::commands::safe_url(&team.paths().remote);
        let mut lines = vec![
            "This piece would go to the team repository, signed as you:".to_owned(),
            String::new(),
            view.bytes.clone(),
        ];
        lines.extend(view.lines.iter().map(|l| visible(l)));
        lines.push(format!(
            "Everyone who can read {} will read it. A withdrawn piece stays in that \
             repository's history and in every clone already made.",
            visible(&repo)
        ));
        if !view.piece.session.title.is_empty() {
            lines.push("The chat's title rides along; --no-title blanks it.".into());
        }
        if what == "turn" {
            lines.push(format!(
                "Turn {which} has {} lines (its prompt, then its final answer); --from and --to \
                 choose them, /knowledge show reads the turn.",
                numbered.len()
            ));
        }
        let text_part = boxed.map(|t| format!(" --text {t}")).unwrap_or_default();
        lines.push(format!(
            "To share it: /team share {} --yes {}{text_part}",
            echo.join(" "),
            view.hash
        ));
        return Ok(Reply::plain(lines.join("\n")).with_data(serde_json::json!({
            "piece": serde_json::from_str::<serde_json::Value>(&view.bytes).unwrap_or_default(),
            "lines": view.lines,
            "hash": view.hash,
            "turn_lines": numbered,
        })));
    };
    let (id, done) = team.share_now(&share, &hash)?;
    Ok(Reply::plain(format!(
        "shared piece {id} with the team: {done} · /team withdraw {id} takes it back (it stays in \
         the history)"
    ))
    .with_data(serde_json::json!({ "id": id })))
}

/// `[A14]` rule 1: turn `n`'s prompt (`raw_prompt` of its starting message: no pasted `@file`,
/// no knowledge block, no reminder) and its final answer (the last assistant text before the
/// next turn), numbered as the journal's `turn` lines say, else as `turn_starts`. A subagent's
/// text is not in the chat's session file.
fn turn_text(
    ctx: &CommandCtx,
    session: &crate::session::Session,
    n: u32,
) -> Option<(String, String)> {
    use hae_protocol::Message;
    let data = ctx.store.as_ref()?.dir.parent()?.to_path_buf();
    let journal = hae_knowledge::journal::journal_path(&data, &session.id)
        .map(|p| hae_knowledge::journal::read(&p))
        .unwrap_or_default();
    let mut starts: Vec<(u32, usize)> = (journal.iter())
        .filter_map(|l| match l {
            hae_knowledge::journal::Line::Turn { turn, message } => {
                Some((*turn, *message as usize))
            }
            _ => None,
        })
        .collect();
    if starts.is_empty() {
        starts = (crate::knowledge::turn_starts(session).into_iter())
            .zip(1..)
            .map(|(i, t)| (t, i))
            .collect();
    }
    starts.sort();
    let at = starts.iter().position(|(t, _)| *t == n)?;
    let start = starts[at].1;
    let end = starts.get(at + 1).map_or(session.messages.len(), |s| s.1);
    let prompt = match session.messages.get(start)? {
        m @ Message::User { .. } => crate::knowledge::said(m).trim().to_owned(),
        _ => return None,
    };
    let answer = (session.messages.get(start + 1..end)?.iter().rev())
        .find_map(|m| match m {
            Message::Assistant {
                content: Some(text),
                ..
            } if !text.trim().is_empty() => Some(text.trim().to_owned()),
            _ => None,
        })
        .unwrap_or_default();
    Some((prompt, answer))
}

/// `--about <path>[:<a>-<b>]`: a file of the project the walk accepts (`.env`, an ignored file
/// or a path outside the project is refused).
fn about_of(ctx: &CommandCtx, word: &str) -> Result<hae_team::chat::PieceAbout, String> {
    let (path, lines) = match word.rsplit_once(':') {
        Some((p, l)) if l.contains('-') || l.chars().all(|c| c.is_ascii_digit()) => (p, Some(l)),
        _ => (word, None),
    };
    let (start, end) = match lines {
        Some(l) => {
            let (a, b) = l.split_once('-').unwrap_or((l, l));
            let num = |s: &str| s.parse::<u32>().map_err(|_| SHARE_USAGE.to_owned());
            (Some(num(a)?), Some(num(b)?))
        }
        None => (None, None),
    };
    let extract = crate::knowledge::extract_config(
        &ctx.loaded.config.knowledge,
        &ctx.loaded.project_root,
        super::secrets_of(&ctx.loaded),
    );
    if !extract.accepts(path) {
        return Err(format!(
            "{} is not a file of this project the map reads",
            visible(path)
        ));
    }
    Ok(hae_team::chat::PieceAbout {
        path: path.trim_start_matches("./").to_owned(),
        start,
        end,
    })
}

fn about_word(a: &hae_team::chat::PieceAbout) -> String {
    match (a.start, a.end) {
        (Some(s), Some(e)) => format!("{}:{s}-{e}", a.path),
        _ => a.path.clone(),
    }
}

fn status_text(s: &TeamStatus) -> String {
    let mut out = Vec::new();
    if let Some(t) = &s.team {
        let name = if t.name.is_empty() {
            t.key.as_str()
        } else {
            t.name.as_str()
        };
        out.push(format!(
            "team {} ({})",
            visible(name),
            visible(&t.repository)
        ));
    }
    out.push(format!(
        "you: {} · {}",
        s.account
            .as_deref()
            .map_or_else(|| "not joined (hae team join)".into(), visible),
        role(s.role)
    ));
    let publish = match s.publish.as_str() {
        "auto" => {
            "publish: AUTO (every session's work record is published without asking)".to_owned()
        }
        p => format!("publish: {p}"),
    };
    out.push(format!("{publish} · level: {}", s.level));
    out.push(match (s.last_sync, s.syncing, s.offline) {
        (None, true, _) => "syncing…".to_owned(),
        (Some(at), true, _) => format!("last sync: {} · syncing…", crate::run::date(at)),
        (Some(at), _, offline) => format!(
            "last sync: {}{}",
            crate::run::date(at),
            if offline { " (offline since)" } else { "" }
        ),
        (None, _, true) => "never synced (offline)".to_owned(),
        (None, _, false) => "never synced".to_owned(),
    });
    out.push(format!(
        "packets published: {} · outbox: {}{}",
        s.packets_published,
        s.outbox,
        if s.outbox > 0 {
            " (/team outbox lists it)"
        } else {
            ""
        }
    ));
    for line in &s.refused {
        out.push(format!("not sent: {line}"));
    }
    if s.merged {
        out.push(hae_team::views::MERGED_NOTE.to_owned());
    }
    for p in &s.pending_publish {
        out.push(format!(
            "pending publish: {} ({} files, {} commits{}) · {}",
            visible(&p.title),
            p.files,
            p.commits,
            p.card_text().map(|c| format!(", {c}")).unwrap_or_default(),
            match &p.folder {
                Some(folder) =>
                    format!("made in {}: open hae there to publish it", visible(folder)),
                None => format!("/team publish {} [--view]", visible(&p.session)),
            }
        ));
    }
    for w in &s.withheld {
        out.push(format!(
            "withheld: {} ({}, {})",
            w.reason,
            visible(&w.login),
            visible(&w.file)
        ));
    }
    for d in &s.directives {
        let state = match d.state {
            DirectiveState::New => "new",
            DirectiveState::Live => "live",
            DirectiveState::Muted => "muted",
            DirectiveState::Expired => "expired",
            DirectiveState::Replaced => "replaced by a newer one",
            DirectiveState::Held => "held: suspicious text, /team allow to accept",
        };
        out.push(format!(
            "directive [{state}{}] {} · {}",
            if d.applies { ", applies" } else { "" },
            visible(&d.title),
            d.key
        ));
    }
    for u in &s.unplanned {
        out.push(format!(
            "unplanned sessions in {}: {}",
            visible(&u.repository),
            u.sessions
        ));
    }
    if let Some(e) = &s.evaluation {
        out.push(evaluation_line(e));
    }
    out.join("\n")
}

pub(super) fn role(role: Role) -> &'static str {
    match role {
        Role::Lead => "lead",
        Role::Member => "member",
        Role::Reader => "reader",
        Role::None => "not on the roster",
    }
}

fn evaluation_line(e: &hae_team::Evaluation) -> String {
    format!(
        "proposer accuracy: top-1 {:.0}% · top-3 {:.0}% over {} links{}",
        e.top1 * 100.0,
        e.top3 * 100.0,
        e.links,
        if e.dropped {
            " · WARNING: dropped more than 15 points"
        } else {
            ""
        }
    )
}

fn show(team: &TeamCore, id: &str) -> Result<Reply, String> {
    let key = if id.starts_with("directive:") {
        id.to_owned()
    } else {
        format!("directive:{id}")
    };
    let node = team
        .store()
        .node(&key)
        .map_err(|e| e.to_string())?
        .filter(|n| n.live())
        .ok_or_else(|| format!("no directive {key}"))?;
    Ok(Reply::plain(format!(
        "{}\n{} · {}\n\n{}",
        visible(&node.label),
        visible(node.author.as_deref().unwrap_or("")),
        node.extra
            .get("valid_from")
            .and_then(|v| v.as_str())
            .unwrap_or(""),
        visible_lines(&node.text)
    )))
}

fn triage(team: &TeamCore, evaluate: bool) -> Result<Reply, String> {
    let store = team.store();
    let own = match team.role() {
        Role::Lead => None,
        _ => Some(team.me().map(|m| m.account).unwrap_or_default()),
    };
    let mut t: Triage =
        hae_team::proposer::triage(&*store, own.as_deref(), now()).map_err(|e| e.to_string())?;
    // A lead's triage also lists the concept proposals waiting for `/ontology accept|reject`.
    if own.is_none() {
        t.concept_proposals = super::ontology::proposals(&team.paths())
            .into_iter()
            .map(Into::into)
            .collect();
    }
    t.evaluation = if evaluate {
        let e = hae_team::proposer::evaluate(&*store, now()).map_err(|e| e.to_string())?;
        Some(team.record_evaluation(e))
    } else {
        team.last_evaluation()
    };
    let mut out = Vec::new();
    for g in &t.groups {
        out.push(format!(
            "{}{} · {} session{}",
            visible(&g.repository),
            g.branch
                .as_deref()
                .map(|b| format!(" @ {}", visible(b)))
                .unwrap_or_default(),
            g.sessions.len(),
            if g.sessions.len() == 1 { "" } else { "s" }
        ));
        for p in &g.proposals {
            out.push(format!(
                "  maybe {} {} ({:.0}%): {}",
                visible(&p.card),
                visible(&p.title),
                p.share * 100.0,
                p.reasons
                    .iter()
                    .map(|r| visible(r))
                    .collect::<Vec<_>>()
                    .join("; ")
            ));
        }
    }
    if t.groups.is_empty() {
        out.push("nothing to triage".to_owned());
    }
    for topic in t.topics.iter().take(10) {
        out.push(format!(
            "topic {} · {} sessions",
            visible(&topic.label),
            topic.sessions
        ));
    }
    if let Some(e) = &t.evaluation {
        out.push(evaluation_line(e));
    }
    let mut data = serde_json::to_value(&t).unwrap_or_default();
    // Coordinator's TK4/TK5 decision: each row says whether this person may act on it (a lead on
    // every group, a member on their own sessions; the member's view holds only those).
    let may_act = matches!(team.role(), Role::Lead | Role::Member);
    if let Some(groups) = data.get_mut("groups").and_then(|g| g.as_array_mut()) {
        for g in groups {
            g["may_act"] = may_act.into();
        }
    }
    Ok(Reply::plain(out.join("\n")).with_data(data))
}

/// `/team triage confirm <repo> <branch|-> <card>` and `/team triage none <repo> <branch|->`
/// (§6.3; coordinator's TK4/TK5 decision): the sessions of that group with no structural or
/// confirmed link, a lead's all of them, a member's own only. Each becomes a signed line of the
/// person's `cards.<key8>.jsonl` (a lead confirming a branch: one line for the branch) and, at
/// once in this person's team store, a confirmed `links` edge (the proposer stops for them; a
/// proposed restatement never lowers it, §3.4) or the session's `extra.no_card`.
fn act(team: &TeamCore, repo: &str, branch: &str, card: Option<&str>) -> Result<Reply, String> {
    let branch = (branch != "-").then_some(branch);
    let me = team.me().ok_or("not joined to the team (hae team join)")?;
    let role = team.role();
    if !matches!(role, Role::Lead | Role::Member) {
        return Err(format!(
            "a {} confirms nothing: only members and leads triage",
            super::team::role(role)
        ));
    }
    let store = team.store();
    let card = match card {
        Some(c) => {
            let node = store
                .node(c)
                .map_err(|e| e.to_string())?
                .filter(|n| n.live());
            if node.is_none_or(|n| n.kind != NodeKind::Card) {
                return Err(format!("no card {c} in the team store"));
            }
            Some(c)
        }
        None => None,
    };
    // Every session of the group (all authors), from the lead's view of the team.
    let all = hae_team::proposer::triage(&*store, None, now()).map_err(|e| e.to_string())?;
    let group = all
        .groups
        .into_iter()
        .find(|g| g.repository == repo && g.branch.as_deref() == branch)
        .ok_or_else(|| {
            format!(
                "no proposals to triage for {repo} {}",
                branch.unwrap_or("-")
            )
        })?;
    let lead = role == Role::Lead;
    let sessions: Vec<_> = group
        .sessions
        .iter()
        .filter(|s| lead || s.author == me.account)
        .collect();
    if sessions.is_empty() {
        return Err(
            "a member triages only their own sessions; this group has none of yours".into(),
        );
    }
    let now = now();
    let line = |session: Option<String>, branch: Option<String>| CardLine {
        v: hae_team::FILE_VERSION,
        at: now,
        kind: if card.is_some() {
            CardLineKind::Link
        } else {
            CardLineKind::NoCard
        },
        card: card.unwrap_or_default().to_owned(),
        session,
        branch,
        lane: None,
        by: me.account.clone(),
    };
    let lines: Vec<CardLine> = match branch {
        Some(b) if lead => vec![line(
            None,
            Some(format!("{}@{b}", repo.trim_start_matches("repo:"))),
        )],
        _ => sessions
            .iter()
            .map(|s| line(Some(s.key.trim_start_matches("ses:").to_owned()), None))
            .collect(),
    };
    let mut done = Vec::new();
    let total = lines.len();
    for l in lines {
        match team.run_verb(&Verb::Card(l)) {
            Ok(d) => done.push(d),
            Err(e) if done.is_empty() => return Err(e),
            Err(e) => {
                return Err(format!(
                    "{} of {total} sessions were written; for the next one: {e}",
                    done.len()
                ));
            }
        }
    }
    let mut batch = Batch::default();
    for s in &sessions {
        match card {
            Some(c) => batch.edges.push(NewEdge {
                src_key: s.key.clone(),
                dst_key: c.to_owned(),
                relation: Relation::Links,
                origin: Origin::User,
                source: "triage".into(),
                confidence: 1.0,
                evidence: Evidence {
                    session: Some("triage".into()),
                    ..Evidence::default()
                },
                valid_from: now,
                trust: Trust::Confirmed,
                author: Some(me.account.clone()),
                packet: None,
                extra: serde_json::json!({"by": "person"}),
            }),
            None => {
                if let Some(n) = store.node(&s.key).map_err(|e| e.to_string())? {
                    let mut extra = n.extra.clone();
                    if !extra.is_object() {
                        extra = serde_json::json!({});
                    }
                    extra["no_card"] = true.into();
                    batch.nodes.push(NewNode {
                        key: n.key,
                        kind: n.kind,
                        label: n.label,
                        text: n.text,
                        origin: n.origin,
                        source: n.source,
                        confidence: n.confidence,
                        evidence: n.evidence,
                        valid_from: n.valid_from,
                        extra,
                        trust: n.trust,
                        author: n.author,
                        packet: n.packet,
                    });
                }
            }
        }
    }
    store.apply(batch, now).map_err(|e| e.to_string())?;
    let what = card.map_or_else(|| "no card".to_owned(), |c| format!("confirmed {c}"));
    Ok(Reply::plain(format!(
        "{what} for {} session{} of {repo} {} ({})",
        sessions.len(),
        if sessions.len() == 1 { "" } else { "s" },
        branch.unwrap_or("-"),
        done.join(", ")
    )))
}
